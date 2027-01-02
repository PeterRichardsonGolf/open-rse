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
use crate::plan::holds::{Extra, Way};
use crate::equipment::Class;
use crate::grenade;
use crate::sim::peek::Peek;
use crate::sim::PLAYER_HP;
use crate::plan::{Grenade, RoeMode, RoeSpeed, Step};

pub mod room;
mod spot;
mod toss;
pub(crate) use toss::release_bars;
use toss::{Found, Search, bad_words, spared, throw_goes_in};
#[cfg(test)]
use toss::checked_aim;
mod way;
pub use spot::{doors_to_open, solve_spot, IN_REACH};
mod waits;
mod doorguard;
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

/// The most points a way round is let grow to
const MOST_ROUND: usize = 24;

/// A second between one change of mode or speed and the next, as the original holds them off
pub const ROE_COOLDOWN: f32 = 1.0;
/// How close the leader comes to the last point of a route for it to count as reached
const LEG_ARRIVE: f32 = 90.0;
/// How far the leader looks ahead from a route point
const ROUTE_AHEAD: f32 = 150.0;
/// How long a leg may make no headway before the step is given up
const LEG_PATIENCE: f32 = 14.0;
/// How much nearer counts as headway
const LEG_HEADWAY: f32 = 40.0;
/// How much higher than its file has it the planner's map keeps a plan's point
const POINT_LIFT: f32 = 10.0;
/// A plan leg's point is reached this near across
const LEG_REACHED: f32 = 5.0;
/// The distance a cautious leader walks before the team regroups at the point he is going to
pub(crate) const CAUTIOUS_REGROUP: f32 = 1600.0;
/// How near, across the floor, every man behind the leader must be for the regroup to end
const REGROUP_CLOSE: f32 = 120.0;
/// The first look-around of a regroup comes after a draw from this many seconds, and each later one
/// after a draw from the second range
pub(crate) const REGROUP_LOOK_FIRST: (f32, f32) = (0.0, 2.0);
pub(crate) const REGROUP_LOOK_EVERY: (f32, f32) = (3.0, 15.0);
/// A man on his spot at a Cover or Defend post first looks around after a draw of his own from this range
const POST_LOOK_FIRST: (f32, f32) = (0.0, 6.0);
/// and after each look again after a draw from this one
const POST_LOOK_EVERY: (f32, f32) = (4.0, 18.0);
/// The one man of a Defend starts on his facing; his first turn to the way behind him comes after a draw
/// from this range
const LONE_TURN_FIRST: (f32, f32) = (3.0, 7.0);
/// and each later turn after one from this
const LONE_TURN_EVERY: (f32, f32) = (3.0, 8.0);
/// The frames a second the character renderer plays a motion at
const LOOK_MOTION_FPS: f32 = 30.0;
/// How far inside a wall's reach our mover may leave a body that slides along it, before it counts as too near the wall
pub(super) const WALL_SLACK: f32 = 2.0;
/// How long a leader steps on from a corner he sees no way from before he gives the point up
const STEP_OFF_LIMIT: f32 = 1.0;
/// ... or this near (a body's radius) when the leader moved this tick and looks this many degrees or more off the way to
/// it: he has passed it
const LEG_PASSED: f32 = 36.25;
const LEG_PASSED_ANGLE: f32 = 120.0;
/// A leg to a point with no other after it ends this near it
pub(super) const LEG_NEAR: f32 = LEG_PASSED + LEG_REACHED;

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
/// How far past its mark a grenade's wind-up is held before the trigger is let go
const LET_GO_PAST: f32 = 0.02;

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
/// How long the carrier of a breaching charge may take to come to where he sets it, and to go back from it
const PLACE_LIMIT: f32 = 10.0;
const BACK_LIMIT: f32 = 6.0;
/// How long a room clear may take at most for its members to come to their sectors (ours)
const CLEAR_LIMIT: f32 = 15.0;
/// How long a member may have no way to his sector of a room clear before he is let off it
const CLEAR_BLOCKED: f32 = 1.5;
const CLEAR_PORTAL_SPAN: f32 = 400.0;
const CLEAR_SWEEP_SCALE: f32 = 0.9;
const CLEAR_LOOK_TEAM_SIZE: usize = 3;
/// The members hold the room cleared on the player's order till the player is this near its point
const ROOM_HOLD_NEAR: f32 = 400.0;
/// par+: rainbow_ai
/// The farthest a man's feet are from a doorway's height and he is still on its floor
const HELD_FLOOR: f32 = 150.0;

/// A step in a team's queue, and whether the player ordered it (it runs even when the team
/// follows the player) or the plan gave it
#[derive(Clone, Debug, PartialEq)]
pub struct Queued {
    pub step: Step,
    pub order: bool,
    /// par+: rainbow_ai
    /// Queued by the team's own search, which alone takes it away again
    pub search: bool,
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
    /// Which peek key he holds as he throws: -1 left, 1 right, 0 upright
    lean: i8,
    /// The share of a full charge he lets go at
    power: f32,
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
pub(crate) const SNIPE_TURN_TOL: f32 = 1.0;

/// How far from the leader the object of an ACTIONS order may be
const OBJECT_ORDER_REACH: f32 = 500.0;
/// The object types an ACTIONS order names, 1 to 7, as an object's `.mso` writes them
pub(super) const OBJECT_TYPES: [&str; 7] = ["Deactivate Security", "Download Files", "Place Camera", "Place Explosives", "Plant Bug", "Disarm Bomb", "Disarm Gun"];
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
    /// The men of the player's team with no spot at a post, each held where he stood when the others were given theirs
    stays: Vec<Spot>,
    /// Seconds each man at a post has left till he next looks around
    looks: Vec<(usize, f32)>,
    /// A lone defender: seconds till he next turns about, whether he looks behind, and the yaw he took at the post
    turn: Option<(f32, bool, f32)>,
    item: Queued,
    /// The plan's own line, where the step under way was made out of it
    said: Option<Step>,
    /// The carrier has said he places the charge
    said_placing: bool,
    /// The door the plan's way opens, whatever its name is or shares
    way_door: Option<usize>,
    began: f32,
    stage: Stage,
    /// par+: rainbow_ai
    /// The search for a throw under way, and the grenade thrown, by its flight's number
    search: Option<Box<Search>>,
    flight: Option<u32>,
    /// Why the throw was last kept in the hand
    kept: Option<String>,
    /// The man given the thrower's spot as he was sent to another place to throw from, and where his own was
    swapped: Option<(usize, V3)>,
    /// The man at the work on an object
    worker: Option<usize>,
    /// Where the way to an object began, the plan's own point, and whether the worker is on his way back to it
    way_in: Option<V3>,
    back: bool,
    /// He has gone back once: finding nothing again, he has no other side to press it from
    went_back: bool,
    /// The point being gone to, on the floor
    goal: Option<V3>,
    /// A plan leg's point as the leg keeps it (`plan_leg`): at the plan's height, moved off the walls, or the corner's cut
    node: Option<V3>,
    /// The shut door a plan leg met, being gathered for and opened
    leg_door: Option<LegDoor>,
    /// The point of the leg the leader goes to by a route: he walks it to its end, and is not asked again whether he could
    /// walk straight at the point
    routed: Option<V3>,
    /// The points of the way round to a plan leg's point still to walk before it (`TeamState::way_on`)
    round: VecDeque<V3>,
    /// When the leader began to step off a corner he sees no way from; long past once he is off it
    stepped_off: Option<f32>,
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
    /// Who has a grenade out for it that has not left his hand
    winding: Option<usize>,
    /// A fight at the doorway has stopped this step, which starts over when it ends (`doorguard`)
    fought: bool,
    aim: Option<Aim>,
    /// When the grenade left the hand
    released: Option<f32>,
    /// When a post's go code came (at once when it names none): the step ends the tick after
    came: Option<f32>,
    /// Whether a post's spots were handed to the members
    handed: bool,
    /// Per-member Snipe progress once the firing list is built
    snipe: Option<SnipeState>,
    /// GrenadeRoom: the go code the stack waited for has come
    cleared: bool,
    /// Whether a breach has looked for its doorway, and whether it is a plain one: no charge on
    /// the team (the door is opened) or no doorway (the team goes to the point)
    door_looked: bool,
    plain: bool,
    pressed_at: f32,
    /// The door was opened for an opener who did not: said once
    forced: bool,
    charge_began: f32,
    /// How long the carrier's work on the charge takes him
    placing: f32,
    swung: bool,
    move_from: Option<(usize, V3)>,
    entry_clear: Option<Box<Running>>,
    clear_entry: Option<(u32, V3)>,
    clear_said: Vec<usize>,
    /// GrenadeRoom: by when a thrower off his spot has to be back on it
    back_by: Option<f32>,
    /// GrenadeRoom: how far the thrower's lean was the tick before, to see it come to rest
    lean_frame: Option<f32>,
    /// GrenadeRoom, an elite team's flashbang: whether the thrower was sent to another place to throw from, where the
    /// flashbang was last seen in the air, and whether it was thrown a second time
    placed: bool,
    burst: Option<V3>,
    retried: bool,
    /// The same: the grenade was seen to pass through the doorway, and the throw was looked for a second time
    through: bool,
    looked_again: bool,
    /// ShotgunBreach: the shooting of the door (`shoot_lock`)
    lock: LockShot,
    /// Where the leader stood when the shooting of a door on his way began
    way_door_point: Option<V3>,
    /// ThrowAt: the throw at a spot as it goes (`spot`)
    throwing: spot::Throwing,
    /// BreachDoor: where each man the charge would hurt is sent, since when; and the points that did not serve
    away: Vec<(usize, V3, f32)>,
    tried: Vec<(usize, V3)>,
}

fn clear_room_at(sim: &Sim, at: V3) -> Option<u32> {
    sim.sht_floor_room(at).or_else(|| {
        sim.level.rooms().locate(at, None).and_then(|i| sim.visibility.number_of(i))
    })
}

/// The room to clear that the straight line from `feet` to `to` leads into, by the level file's links: its number, the
/// line's way through the doorway, and the room's path node at that doorway, none where the file gives none
fn link_ahead(sht: &crate::sht::Sht, feet: V3, to: V3) -> Option<(u32, u32, V3, f32, Option<V3>)> {
    let at = sht.area_of(feet)?;
    let link = sht.links.iter().find(|link| {
        link.ends.iter().any(|e| e.0 == at.0) && link.ends.iter().any(|e| e.0 != at.0) && crate::sht::link_crossed(link, feet, to)
    })?;
    let other = link.ends[usize::from(link.ends[0].0 == at.0)];
    let node = link.node_in(other.0, other.1).and_then(|n| sht.rooms[other.0].areas.get(other.1)?.nodes.get(n as usize));
    let [a, b] = link.line;
    let [x, z] = link.normal;
    Some((sht.rooms[at.0].number()?, sht.rooms[other.0].number()?, [x, 0.0, z], (b[0] - a[0]).hypot(b[1] - a[1]), node.map(|n| n.pos)))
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

/// The room to clear ahead of a leader at `feet`: its number, the way into it, and the point its places are laid round
/// (none: there is nowhere to clear it from). With a level file, the room the straight line to `to`, the next point of his
/// way, leads into. A map with none has no way graph: there it is the room he has just stepped into from `from`, round
/// where he stands.
fn room_ahead(sim: &Sim, from: Option<V3>, feet: V3, to: Option<V3>) -> Option<(u32, V3, Option<V3>)> {
    let (old, new, normal, span, centre, start, end) = match &sim.sht {
        Some(sht) => {
            let to = to?;
            let (old, new, normal, span, node) = link_ahead(sht, feet, to)?;
            (old, new, normal, span, node, feet, to)
        }
        None => {
            let from = from?;
            let (old, new, normal, span) = crossed_map_portal(sim, from, feet)?;
            (old, new, normal, span, Some(feet), from, feet)
        }
    };
    if old == new || sim.cleared_rooms.contains(&new) || span <= f32::EPSILON || span > CLEAR_PORTAL_SPAN {
        return None;
    }
    if sim.level.rooms().rooms[sim.visibility.index_of(new)?].flash_space != crate::map::FlashSpace::Enclosed {
        return None;
    }
    let direction = if (end[0] - start[0]) * normal[0] + (end[2] - start[2]) * normal[2] < 0.0 { -1.0 } else { 1.0 };
    Some((new, normal.map(|v| v * direction), centre))
}

/// Whether the man `slot` has a threat that keeps him from calling a room clear: by the original's rules (`brain`) the terrorist
/// he has made out and fights, else any in his view
fn sees_clear_threat(members: &[Member], sim: &Sim, slot: usize, brain: bool) -> bool {
    members.iter().find(|m| m.slot == slot).is_some_and(|member| {
        if brain {
            return member.target.is_some();
        }
        let (yaw, all_round) = member.view(sim.time);
        !scan(sim, slot, sim.eye(slot), yaw, all_round).is_empty()
    })
}

/// What the man whose wait for a go code ends says of it; `chance` and `third` are two draws from 0 up to 1
fn go_answer(mode: RoeMode, speed: RoeSpeed, chance: f32, third: f32) -> Option<u8> {
    let share = match speed {
        RoeSpeed::Cautious => 0.0,
        RoeSpeed::Normal => 0.5,
        RoeSpeed::Blitz => 0.75,
    };
    if mode != RoeMode::Engage || chance >= share {
        return None;
    }
    let name = if third < 0.33 {
        "cmon"
    } else if third < 0.67 {
        "gogo"
    } else {
        "mvit"
    };
    crate::voice::kind_of(name)
}

/// par+: rainbow_ai
/// One more reason for the message line: two of one tick are both told
pub(super) fn also_tell(told: &mut Option<String>, why: String) {
    *told = Some(match told.take() {
        Some(first) => format!("{first}; {why}"),
        None => why,
    });
}

/// par+: rainbow_ai
/// Why an order was called off or skipped, as the message line says it, from the reason the step logs. None for a step that
/// is not a room order or a post.
fn called_off_words(step: &Step, detail: &str) -> Option<String> {
    let order = match step {
        Step::GrenadeRoom { grenade: Grenade::Flashbang, .. } => "Flash",
        Step::GrenadeRoom { .. } => "Frag",
        Step::BreachDoor { .. } => "Breach",
        Step::Snipe { .. } => "Snipe",
        Step::Cover { .. } => "Cover",
        Step::Defend { .. } => "Defend",
        _ => return None,
    };
    if let Some(what) = detail.strip_prefix("no one carries a ") {
        return Some(match what {
            "flashbang" => "No flashbangs".to_string(),
            "frag grenade" => "No frags".to_string(),
            other => format!("No {other}"),
        });
    }
    if detail.starts_with("replaced by") {
        return Some(format!("{order} called off: another order"));
    }
    let has = |words: &[&str]| words.iter().any(|w| detail.contains(w));
    let why = if detail.starts_with("no doorway") {
        return Some("No door".to_string());
    } else if has(&["from where it would land", "it would hurt"]) {
        "too close"
    } else if has(&["hostage"]) {
        "a hostage is in the way"
    } else if has(&["friend", "doorway from the team's side"]) {
        "a teammate is in the way"
    } else if has(&["is down", "no thrower"]) {
        "the man for it is down"
    } else if has(&["is jammed"]) {
        "the door is jammed"
    } else if has(&["not open", "stayed shut", "shoot the lock"]) {
        "the door stayed shut"
    } else if has(&["no way", "no floor", "no headway", "could not get", "cannot get clear", "no room"]) {
        "can't get there"
    } else {
        "can't be done"
    };
    Some(format!("{order} called off: {why}"))
}

/// Two draws from 0 up to 1 for the radio, from the time and the speaker, so the sim's own numbers are not touched
fn radio_draws(now: f32, slot: usize) -> (f32, f32) {
    let mix = u64::from(now.to_bits()) ^ (slot as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mix = (mix ^ (mix >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let mix = (mix ^ (mix >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    let part = |bits: u64| (bits & 0xFFFF) as f32 / 65536.0;
    (part(mix >> 16), part(mix >> 40))
}

fn room_clear_line(slot: usize) -> Said {
    Said { line: Line::Kind(voice::K_CLEAR), speaker: slot, roll: slot as u32, then: None, due: 0.0, idle: false }
}

impl Running {
    /// The step begun again as it was given, its stack, its go code and its grenade or charge to come anew
    fn start_over(&mut self, now: f32) {
        let mut item = self.item.clone();
        item.step = self.said.clone().unwrap_or(item.step);
        *self = Running::new(item, now);
    }

    /// The same after a fight: a go code that came is not asked for again, and a grenade thrown before still counts
    fn start_over_after_fight(&mut self, now: f32) {
        let (cleared, retried) = (self.cleared, self.retried);
        self.start_over(now);
        (self.cleared, self.retried) = (cleared, retried);
    }

    fn new(item: Queued, now: f32) -> Running {
        Running { search: None, flight: None, kept: None, swapped: None, stays: Vec::new(), looks: Vec::new(), turn: None, said: None, way_door: None, item, began: now, stage: Stage::Go, worker: None, goal: None, node: None, leg_door: None, routed: None, round: VecDeque::new(), stepped_off: None, best: f32::INFINITY, best_at: now, arrived: None, until: 0.0, door: None, doorway: None, doors: Vec::new(), opener: None, spots: Vec::new(), thrower: None, winding: None, fought: false, cleared: false, aim: None, released: None, came: None, handed: false, door_looked: false, plain: false, throwing: spot::Throwing::default(),
            back_by: None, lean_frame: None, placed: false, burst: None, retried: false, through: false, looked_again: false, lock: LockShot::default(), way_door_point: None, away: Vec::new(), tried: Vec::new(), pressed_at: f32::NEG_INFINITY, forced: false, charge_began: 0.0, placing: 0.0, swung: false, move_from: None, way_in: None, back: false, went_back: false, entry_clear: None, clear_entry: None, clear_said: Vec::new(), snipe: None, said_placing: false }
    }

    /// par+: rainbow_ai
    /// Whether its grenade went through its doorway and off in the room behind it, on that floor
    fn went_in(&self, sim: &Sim) -> bool {
        let (Some(d), Some(at)) = (self.doorway, self.burst) else { return false };
        if !self.through || d.depth(at) <= 0.0 || at[1] < d.centre[1] - HELD_FLOOR || at[1] > d.centre[1] + 2.0 * HELD_FLOOR {
            return false;
        }
        let behind = sim.standing_rooms(d.inside(HIT_RADIUS), None).0;
        let there = sim.standing_rooms(at, None).0;
        behind.is_empty() || there.is_empty() || there.iter().any(|n| behind.contains(n))
    }

    /// The step as it goes back in the queue: the plan's own line, to be made of afresh
    fn into_item(self) -> Queued {
        match self.said {
            Some(step) => Queued { step, ..self.item },
            None => self.item,
        }
    }

    fn becomes(&mut self, step: Step) {
        let was = std::mem::replace(&mut self.item.step, step);
        self.said.get_or_insert(was);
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
    /// He walks backward
    pub back: bool,
    /// He walks the way he faces
    pub ahead: bool,
    /// He stays crouched if he is, rather than stand up
    pub as_he_is: bool,
    /// The peek key held: -1 left, 1 right
    pub lean: i8,
    /// He keeps the run and the crouch of his own walk
    pub keep_pace: bool,
    /// The reload key
    pub reload: bool,
}

/// Whether the use key of the man `slot`, turned to the shut door `door`, works it from where he stands: from farther he
/// walks on to it first. Older recordings' key reaches farther than he ever stands
fn key_reaches(sim: &Sim, slot: usize, door: usize) -> bool {
    let eye = sim.eye(slot);
    let to = sub(sim.doors[door].center(sim.door_states[door].open), eye);
    let away = length(to).max(1.0);
    !sim.charge_rules || sim.usable_door(eye, to.map(|v| v / away)) == Some(door)
}

/// Whether the man `slot`, walking straight at the shut door `door`, comes to where his use key works it
fn walks_to_door(sim: &Sim, slot: usize, door: usize) -> bool {
    let at = sim.doors[door].center(sim.door_states[door].open);
    let mut body = sim.players[slot].player;
    let up = sub(sim.eye(slot), body.pos);
    let pace = sim.world.params().radius;
    // As many paces as the straight way has: a man who slides along a wall does not get there in them
    for _ in 0..=(flat(body.pos, at) / pace).ceil() as usize {
        let eye = [0, 1, 2].map(|k| body.pos[k] + up[k]);
        let to = sub(at, eye);
        let away = length(to).max(1.0);
        if sim.usable_door(eye, to.map(|v| v / away)) == Some(door) {
            return true;
        }
        let far = flat(body.pos, at).max(1.0);
        sim.world.step(&mut body, [to[0] / far * pace, to[2] / far * pace], super::super::TICK);
    }
    false
}

/// A team's own state: its plan's steps and the rules it is under
#[derive(Clone, Debug)]
pub struct TeamState {
    /// The player's man, when this is the team he leads: he is one of its number
    pub(super) player_man: Option<usize>,
    /// The post of the plan the player has reached, while the team he leads holds it
    at_post: Option<Box<Running>>,
    /// The plan's number for the team
    pub number: u32,
    pub mode: RoeMode,
    pub speed: RoeSpeed,
    /// Whether the team keeps to the player rather than running its plan: only the player's team
    /// has anyone to follow
    pub follow: bool,
    /// Whether the leader stands this tick only to wait for a man left far behind him: set by whichever
    /// brain walks the team, read by its search
    pub(super) leader_waits: bool,
    /// How long the team's room steps have waited on fights at their doorways (`doorguard`)
    door_fight: crate::sim::brain::pinned::Hold,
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
    /// The doorway of a breached room held: the player releases it by coming in, not only near
    held_door: Option<Doorway>,
    /// The room behind `held_door`
    held_room: u32,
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
    /// The man winding up a throw for the step under way, as of the last tick
    winding: Option<usize>,
    /// When the team set out for the wait it is on its way to or waiting at: when its plan began to
    /// run, or the last wait ended. A go code given since then counts for the wait
    /// (`code_in`'s `early_counts`).
    set_out: Option<f32>,
    /// Since when a go code counts for the coming wait because the team was held by fire on its way
    /// there (ours, elite): a code given meanwhile is not lost
    /// par+: rainbow_ai
    held_from: Option<f32>,
    /// Whether a go code given since the team set out still counts, however old: not for the original AI
    /// par+: rainbow_ai
    early_codes: bool,
    /// Whether the player has sent the team somewhere since the step under way began: fire holds no
    /// team against his order
    player_sent: bool,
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
    /// The cautious walk's count: the distance the leader has moved since the last regroup, frozen
    /// (`f32::MIN`) once past `CAUTIOUS_REGROUP` until the regroup that follows has ended
    pub cautious_walked: f32,
    /// Where the leader stood at the last tick the count ran, and when
    walk_last: Option<(f32, usize, V3)>,
    /// The regroup under way, at the point the MoveTo reached
    regroup: Option<Regroup>,
    /// The way round to the plan's next point, from the point just done, for the step that goes there: that point as the plan
    /// has it, and the points to walk before it
    way_on: Option<(V3, VecDeque<V3>)>,
    /// For the event log only: where the leader stands on a walk to a point, since when, and when that was last told
    standing: Option<(V3, f32, f32)>,
    /// The meeting point, time or quiet the team waits for (`waits`)
    pub waits: waits::Waits,
}

/// Who keeps a team from being closed up
#[derive(Clone, Copy, Debug, PartialEq)]
enum Behind {
    Man(usize),
    Hostage(usize),
}

/// How long a leader stands on his walk before the log says what for, and how long until it says so again
const STANDS_TOLD: f32 = 5.0;
const STANDS_AGAIN: f32 = 10.0;

/// A regroup (the leader waiting for those behind him to close up) while it lasts
#[derive(Clone, Copy, Debug)]
struct Regroup {
    /// When the leader next asks for a look-around
    look_at: f32,
}

impl Default for TeamState {
    fn default() -> TeamState {
        TeamState { player_man: None, number: 0, mode: RoeMode::Engage, speed: RoeSpeed::Normal, follow: true, leader_waits: false, door_fight: Default::default(), queue: VecDeque::new(), plan: Vec::new(), cur: None, owns_order: false, planned: 0, finished: 0, held: Vec::new(), held_at: [0.0; 3], held_door: None, held_room: 0, room: None, search: None, search_end: None, search_hold: false, stack_first: None, winding: None, set_out: None, held_from: None, early_codes: false, player_sent: false, post_came: None, led_by: None, event_point: None, hps: Vec::new(), hurt_at: f32::NEG_INFINITY, room_calls: VecDeque::new(), elite_reported_rooms: Default::default(), pending_cleared: Vec::new(), elite_called: Default::default(), cautious_walked: 0.0, walk_last: None, regroup: None, way_on: None, standing: None, at_post: None, waits: Default::default() }
    }
}

impl TeamState {
    /// The step being carried out, if any
    /// Whether the team holds a Cover, Defend or Snipe post of its plan: it has come to it
    pub fn at_post(&self) -> bool {
        self.cur.as_ref().is_some_and(|r| r.stage != Stage::Go && matches!(r.item.step, Step::Cover { .. } | Step::Defend { .. } | Step::Snipe { .. }))
    }

    /// A test's men holding a room they breached
    #[cfg(test)]
    pub(in crate::sim::squad) fn hold_for_test(&mut self, spots: Vec<Spot>) {
        self.held = spots;
    }

    /// Whether `slot` has a sector of a room the team is clearing, or holds since it did
    pub(super) fn has_sector(&self, slot: usize) -> bool {
        self.held.iter().chain(self.cur.iter().filter(|r| matches!(r.item.step, Step::ClearRoom { .. })).flat_map(|r| &r.spots)).any(|s| s.slot == slot)
    }

    /// Whether `slot` covers a doorway for the team: a room held behind one, a post, or a room
    /// step's work at one
    pub(super) fn covers_door(&self, slot: usize) -> bool {
        self.held.iter().any(|s| s.slot == slot) || self.on_post_step() || self.room_step().is_some()
    }

    /// Whether the step under way is a post's: its holder has the post's own looks
    pub(super) fn on_post_step(&self) -> bool {
        // The team the player leads keeps his post's spots apart from its own steps
        self.at_post.is_some() || self.cur.as_ref().is_some_and(|r| matches!(r.item.step, Step::Cover { .. } | Step::Defend { .. } | Step::Snipe { .. }))
    }

    /// The go code the post the team holds waits for, until it comes; None at no post, or at one that waits for none
    pub fn post_code(&self) -> Option<i32> {
        let r = self.cur.as_ref().filter(|r| self.at_post() && r.came.is_none())?;
        match r.item.step {
            Step::Cover { code, .. } | Step::Defend { code, .. } | Step::Snipe { code, .. } => Some(code).filter(|c| (0..4).contains(c)),
            _ => None,
        }
    }

    /// The go code the team waits for at a door: stacked to throw through it, or its charge set; None on its way and once it came
    pub fn door_code(&self) -> Option<i32> {
        let r = self.cur.as_ref().filter(|r| r.arrived.is_some())?;
        match (&r.item.step, r.stage) {
            (Step::GrenadeRoom { n, .. }, Stage::Stack) | (Step::BreachDoor { n, .. }, Stage::Detonate) => Some(*n).filter(|c| (0..4).contains(c)),
            _ => None,
        }
    }

    /// Whether the plan has nothing more to do: every step is done, or the last is a post the team has come to
    pub(super) fn plan_over(&self) -> bool {
        self.queue.is_empty() && self.cur.as_ref().is_none_or(|r| r.arrived.is_some() && matches!(r.item.step, Step::Cover { .. } | Step::Defend { .. } | Step::Snipe { .. }))
    }

    /// The point of the plan's leg under way, as its file has it
    pub(super) fn leg_at(&self) -> Option<V3> {
        match self.cur.as_ref()?.item.step {
            Step::MoveTo { at, .. } => Some(at),
            _ => None,
        }
    }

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
        // A meeting point, time or quiet is at the point before it, which has no word of its own
        let held = waits && self.plan.get(at).is_some_and(|s| crate::plan::holds::Hold::on(s).is_some());
        let here = if waits { route.iter().rposition(|p| p.step < at && (held || matches!(p.action, Some(crate::waypoint::ActionWord::Wait(_))))) } else { None };
        here.or_else(|| route.iter().position(|p| p.step >= at))
    }

    /// A cautious leader's walk adds the distance (3D) he moved since the last tick to the count; past `CAUTIOUS_REGROUP` the
    /// count freezes and the regroup waits for the point being gone to. True when the count has just frozen. Only a leader
    /// who was counted the tick before (the same man) adds.
    pub(super) fn count_walk(&mut self, now: f32, lead: usize, me: V3) -> bool {
        let before = self.walk_last.replace((now, lead, me));
        if self.speed != RoeSpeed::Cautious || self.cautious_walked < 0.0 {
            return false;
        }
        let Some((_, _, from)) = before.filter(|&(t, who, _)| who == lead && now - t < 2.0 * TICK) else { return false };
        self.cautious_walked += dist3(me, from);
        if self.cautious_walked > CAUTIOUS_REGROUP {
            self.cautious_walked = f32::MIN;
            return true;
        }
        false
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
        self.waits.clear();
        // The wait that went with the point goes with it; the count stays frozen for the next
        self.regroup = None;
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
        self.player_cursor_with(feet, codes, now, original, true, 0.0)
    }

    /// `player_cursor` where a frozen cautious count has the team wait at a point until `gathered` (the men behind have closed
    /// up), the first look-around coming `look_in` seconds after it begins
    pub(super) fn player_cursor_with(&mut self, feet: V3, codes: &[f32; 4], now: f32, original: bool, gathered: bool, look_in: f32) -> Vec<Step> {
        let mut handed = Vec::new();
        while let Some(at) = self.queue.iter().position(|q| !q.order) {
            let q = &self.queue[at];
            match &q.step {
                Step::MoveTo { at, .. } => {
                    let d2 = (0..3).map(|k| (at[k] - feet[k]).powi(2)).sum::<f32>();
                    if d2 >= PLAYER_POINT_REACH * PLAYER_POINT_REACH {
                        return handed;
                    }
                    // His count has frozen: the team waits at this point until it has closed up on him, as for a leader the AI plays
                    if original && self.cautious_walked < 0.0 {
                        if self.regroup.is_none() {
                            self.regroup = Some(Regroup { look_at: now + look_in });
                        }
                        if !gathered || self.regroup.is_none() {
                            return handed;
                        }
                        self.regroup = None;
                        self.cautious_walked = 0.0;
                    }
                }
                Step::Mode(m) => self.mode = *m,
                Step::Speed(s) => self.speed = *s,
                Step::WaitFor { code } => {
                    let code = *code;
                    if (0..4).contains(&code) || crate::plan::holds::Hold::of(code).is_some() {
                        let since = *self.set_out.get_or_insert(now);
                        if !self.may_go(codes, code, now, since, since, original) {
                            return handed;
                        }
                    }
                    self.set_out = None;
                }
                // The order of the launcher's plan is the team's to carry out
                s @ Step::Other(_) if Extra::of(s).is_some() => handed.push(s.clone()),
                Step::ManipulateObject { .. } | Step::Other(_) => {}
                // A post: reached once his feet come within 325 of it, then its go code comes (at
                // once when it names none) and it is passed the tick after
                Step::Cover { at, code, .. } | Step::Defend { at, code } | Step::Snipe { at, code, .. } => {
                    let (at, code) = (*at, *code);
                    match self.post_came {
                        Some(t) if now > t => self.post_came = None,
                        Some(_) => return handed,
                        None => {
                            let d2 = (0..3).map(|k| (at[k] - feet[k]).powi(2)).sum::<f32>();
                            if d2 >= PLAYER_POINT_REACH * PLAYER_POINT_REACH {
                                return handed;
                            }
                            let since = *self.set_out.get_or_insert(now);
                            if self.may_go(codes, code, now, since, since, original) {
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
        self.cur.as_ref().or(self.at_post.as_deref()).and_then(|r| r.snipe.as_ref())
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

    /// Fire holds the team at `now`: a go code from now on is kept for the wait ahead
    pub(super) fn drop_step(&mut self) {
        self.cur = None;
    }

    pub(super) fn note_held(&mut self, now: f32) {
        self.held_from.get_or_insert(now);
    }

    /// The time from which a go code counts for a wait come to at `since`
    fn code_since(&self, since: f32) -> f32 {
        self.held_from.map_or(since, |held| since.min(held))
    }

    /// Whether the player has sent the team somewhere since the step under way began
    pub(super) fn player_sent(&self) -> bool {
        self.player_sent
    }

    /// The player has sent the team somewhere (`Squad::send_to`, `Squad::stack_at`)
    pub(super) fn note_player_sent(&mut self) {
        self.player_sent = true;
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

    /// A test's way to pass the room step's throw to another man, as a step begun again may
    #[cfg(test)]
    pub(in crate::sim::squad) fn hand_room_step(&mut self, to: usize) {
        if let Some(r) = self.cur.as_mut() {
            r.thrower = Some(to);
        }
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

/// How long the look-around motion for a standing or a crouched man plays, in seconds, from its file
/// (none when the file is not there)
fn look_around_seconds(crouched: bool) -> Option<f32> {
    static LENGTHS: std::sync::OnceLock<[Option<f32>; 2]> = std::sync::OnceLock::new();
    LENGTHS.get_or_init(|| crate::sim::characters::CLEAR_LOOK_MOTIONS.map(|name| crate::sim::characters::load_motion(name).map(|m| m.frames as f32 / LOOK_MOTION_FPS)))[usize::from(crouched)]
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

/// The strip's key for a team waiting for the men behind its leader to close up
pub const STACKING_KEY: &str = "TEAM_ACTION_STACKING";
/// The caption of a team whose leader opens a door on his way
pub const OPENING_KEY: &str = "TEAM_ACTION_OPENINGDOOR";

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
        Step::Other(_) => match Extra::of(s) {
            Some(Extra::Throw { .. }) => "ThrowAt",
            Some(Extra::Way { .. }) => "TakeDoor",
            Some(Extra::Clear { .. }) => "ClearBehind",
            Some(Extra::Search { .. }) => "SearchFromHere",
            None => "Other",
        },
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
        Some(s @ Step::Other(_)) => Extra::of(s).and_then(|x| match x {
            Extra::Throw { grenade, .. } => Some((if grenade == Grenade::Flashbang { "TEAM_ACTION_FLASHBANG" } else { "TEAM_ACTION_GRENADE" }, None)),
            Extra::Way { way: Way::Flash, .. } => Some(("TEAM_ACTION_FLASHBANG", None)),
            Extra::Way { way: Way::Breach, .. } => Some(("TEAM_ACTION_BREACHINGDOOR", None)),
            Extra::Way { way: Way::Open, .. } => Some(("TEAM_ACTION_SPECIAL", None)),
            Extra::Clear { .. } | Extra::Search { .. } => None,
        }),
        Some(Step::ClearRoom { .. }) => None,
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
    /// The words for a meeting point, a time or quiet the step waits for, which the strip and the
    /// boxes show where a go code's letter stands: MEET-2, COVERING-14, WAIT-QUIET
    pub hold: Option<String>,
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
pub(super) fn is_kind(def: &crate::equipment::GrenadeDef, kind: Grenade) -> bool {
    match kind {
        Grenade::Flashbang => def.class == Class::Flashbang,
        Grenade::FragGrenade => def.class == Class::Frag && def.name.eq_ignore_ascii_case("FragGrenade"),
    }
}

/// Whether the grenade in `p`'s hand is of `kind`
pub(super) fn holding_kind(p: &PlayerState, kind: Grenade) -> bool {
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

/// Where a body can stand at a plan's point: the point, or the point moved out to a body's radius off the walls it is
/// nearer to, one wall after the other; None when the walls' pushes leave it where it was
pub(super) fn off_the_walls(sim: &Sim, p: V3) -> Option<V3> {
    let height = sim.world.params().height;
    match sim.sht.as_ref().and_then(|sht| crate::sim::sweep::push_out(sht, p, p, LEG_PASSED, height)) {
        Some((q, _)) if flat(p, q) < 1e-4 => None,
        Some((q, _)) => Some(q),
        None => Some(p),
    }
}

/// Whether the lines from `a` to `b` and from `c` to `d`, across the floor, cross
fn crossed(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> bool {
    let side = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
    side(a, b, c) * side(a, b, d) <= 0.0 && side(c, d, a) * side(c, d, b) <= 0.0
}

/// The shut door a plan leg has met (`door_on_leg`)
#[derive(Clone, Copy, Debug)]
struct LegDoor {
    door: usize,
    /// The team is with the leader: the door is being opened
    gathered: bool,
    /// Since when it has been
    since: f32,
    /// When the leader next looks round while he waits
    look_at: f32,
    /// Its lock was to be shot open, and that is over
    shot: bool,
}

/// The room (its number) over whose floor `p` is
fn room_at(sim: &Sim, p: V3) -> Option<u32> {
    if sim.sht.is_some() {
        return sim.sht_floor_room(p);
    }
    sim.level.rooms().locate(p, None).and_then(|i| sim.level.rooms().rooms[i].section_name.parse().ok())
}

/// A point the man `slot` can walk to where the charges of `by` would not hurt him, not one of `tried`: back from the door at
/// `c` on the team's side of the doorway `d`, straight or to a side
fn clear_of_charge(sim: &mut Sim, by: usize, slot: usize, d: &Doorway, c: V3, tried: &[(usize, V3)]) -> Option<V3> {
    let feet = sim.players[slot].player.pos;
    let (n, side) = (d.normal, [d.normal[2], 0.0, -d.normal[0]]);
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let ways = [(1.0, 0.0), (half, half), (half, -half), (0.0, 1.0), (0.0, -1.0)];
    for far in [room::CHARGE_BACK, 2.0 * room::CHARGE_BACK] {
        for (out, along) in ways {
            let p = [c[0] + far * (out * n[0] + along * side[0]), feet[1], c[2] + far * (out * n[2] + along * side[2])];
            let Some(to) = spot_floor(sim, p) else { continue };
            if tried.iter().any(|t| t.0 == slot && flat(t.1, to) < 1.0) || sim.charge_endangers(by, slot, to) {
                continue;
            }
            let walks = if sim.sht.is_some() { leg_way(sim, feet, to).is_some() } else { sim.world.clear_body_sweep(feet, to, sim.world.params().radius) };
            if walks {
                return Some(to);
            }
        }
    }
    None
}

/// Whether a door is shut, and not on its way open
pub(super) fn door_is_shut(sim: &Sim, door: usize) -> bool {
    sim.door_states.get(door).is_some_and(|d| d.open == 0.0 && !d.opening)
}

/// Whether a door stands part open and is held there: aimed where it is, or stopped
fn door_is_held(sim: &Sim, door: usize) -> bool {
    sim.door_states.get(door).is_some_and(|d| d.open > 0.0 && d.open < 1.0 && (d.still || d.aim.is_some_and(|a| (d.open - a).abs() < 1e-3)))
}

/// Whether a door's leaf is on its way, or held on it by a man
fn door_is_moving(sim: &Sim, door: usize) -> bool {
    sim.door_states.get(door).is_some_and(|d| d.aim.is_none() && !d.still && if d.opening { d.open < 1.0 } else { d.open > 0.0 })
}

/// Whether a body walks straight from `a` to `b` on the level's floors, and then whether a ledge crosses the way; None when
/// something blocks it, or a ladder's wall crosses it: that way is climbed, by the route (the original's walk test passes
/// over a ladder's wall, and its men walk off a roof or climb back up for it: its own bug, fixed by default)
pub(crate) fn leg_way(sim: &Sim, a: V3, b: V3) -> Option<bool> {
    use crate::sim::sweep::{Sweep, sweep_with_radius};
    let Some(sht) = sim.sht.as_ref() else { return Some(false) };
    let (a, b) = (floor_of(sim, a)?, floor_of(sim, b)?);
    let (low, high) = (a[1].min(b[1]), a[1].max(b[1]));
    if high - low > sim.world.params().step_up && sht.ladder_walls().any(|(_, w)| w.bottom < high && w.top > low && crossed([a[0], a[2]], [b[0], b[2]], w.from, w.to)) {
        return None;
    }
    match sweep_with_radius(sht, a, b, 0.9 * LEG_PASSED) {
        Sweep::Clear => Some(false),
        Sweep::Ledge => Some(true),
        Sweep::Blocked => None,
    }
}

/// How a plan's leader gets from one point to the next when the straight way is blocked (`way_round`)
enum Round {
    /// By these points, the first the one he comes from; the next point itself is not among them
    Way(VecDeque<V3>),
    /// By a ladder, or by a part of the way he does not walk straight: his own route takes him, from the point
    Ladder,
    /// The level's file has no way
    None,
}

/// The way from `a` to `b`, two points of a plan with something between them
fn way_round(sim: &Sim, a: V3, b: V3) -> Round {
    let Some(sht) = sim.sht.as_ref() else { return Round::Ladder };
    if sht.ladder_walls().any(|(_, w)| crossed([a[0], a[2]], [b[0], b[2]], w.from, w.to)) {
        return Round::Ladder;
    }
    let Some(way) = crate::sim::area_path::find(sht, a, b) else { return Round::None };
    if way.windows(2).any(|w| leg_way(sim, w[0], w[1]).is_none()) {
        return Round::Ladder;
    }
    let mut points = VecDeque::from(way);
    points.pop_back();
    Round::Way(points)
}

/// A point of a plan file as the planner's map keeps it, `POINT_LIFT` higher
fn plan_point(at: V3) -> V3 {
    [at[0], at[1] + POINT_LIFT, at[2]]
}

/// A point of the floor at or near `at`, as a plan gives it (a little above its floor)
pub(crate) fn floor_of(sim: &Sim, at: V3) -> Option<V3> {
    sim.world.ground_at(at[0], at[2], at[1] + 100.0).map(|y| [at[0], y, at[2]])
}

/// The point `c` of the corner cut, put over the floor a man who goes there from `me` comes to when none is near its own
/// height: up a wall he climbs, the way to the plan's next point rises slower than the floor does
fn on_the_way_up(sim: &Sim, me: V3, c: V3) -> Option<V3> {
    if floor_of(sim, c).is_some() {
        return Some(c);
    }
    let sht = sim.sht.as_ref()?;
    let area = sht.step_area(sht.area_of(me)?, me, c);
    sht.top_floor(area, c[0], c[2]).map(|y| plan_point([c[0], y, c[2]]))
}

/// Whether the straight walk from `base` to `at` at `radius` is clear of walls and ledges
pub(crate) fn post_way_clear(sim: &Sim, base: V3, at: V3, radius: f32) -> bool {
    match sim.sht.as_ref() {
        Some(sht) => crate::sim::sweep::sweep_with_radius(sht, base, at, radius).clear(),
        None => true,
    }
}

/// The floor under `p` when it is near `p`'s height, a spot a body fits on
pub(crate) fn spot_floor(sim: &Sim, p: V3) -> Option<V3> {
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

/// How many times a leaned aim is taken again from the eye the last one put him at, until the two agree
const AIM_ROUNDS: usize = 6;

/// How the thrower aims at the doorway: level at one of the original's points on it, taken from upright or from
/// a lean toward the doorway, among those from which the grenade, flown as it will fly, gets through the opening
/// without striking it. Where neither gets it through, upright at the original's point.
fn throw_aim(sim: &Sim, d: &Doorway, thrower: usize, kind: Grenade, always_lean: bool) -> Aim {
    let man = sim.players[thrower].player;
    let clear = |a: V3, b: V3| grenade_clear(sim, a, b);
    let upright = sim.eye_at(man.pos, man.crouched, None, 0);
    let aimed = |eye: V3, to: V3, lean: i8| Aim { yaw: yaw_of(sub(to, eye)), pitch: 0.0, at: to, lean, power: room::THROW_POWER };
    // Where the eye is, aiming at `to`: a lean's side goes by the way he faces, and he faces `to` from there
    let eye_for = |to: V3, lean: i8| {
        let mut eye = upright;
        for _ in 0..if lean == 0 { 0 } else { AIM_ROUNDS } {
            eye = eye_leaned(sim, thrower, yaw_of(sub(to, eye)), lean);
        }
        eye
    };
    let middle = [d.centre[0], upright[1], d.centre[2]];
    // The stock team's thrower leans toward the doorway at every throw, with no test first
    if always_lean {
        let off = |lean: i8| d.across(eye_for(middle, lean)).abs();
        let lean = if off(1) < off(-1) { 1 } else { -1 };
        let eye = eye_for(middle, lean);
        let open = |_: V3, to: V3| {
            let from = eye_for(to, lean);
            clear(from, to) && !(sim.blast_rules && strikes_the_opening(sim, d, from, to, man.crouched, kind))
        };
        let to = room::aim_point(d, eye, open).or_else(|| room::aim_point(d, eye, clear)).unwrap_or(middle);
        return aimed(eye_for(to, lean), to, lean);
    }
    if sim.blast_rules {
        for lean in [0, -1, 1] {
            let eye = eye_for(middle, lean);
            // Only a lean toward the doorway
            if lean != 0 && d.across(eye).abs() >= d.across(upright).abs() {
                continue;
            }
            let through = |_: V3, to: V3| {
                let from = eye_for(to, lean);
                (lean == 0 || sim.can_lean(thrower, lean > 0, crate::sim::quantize(yaw_of(sub(to, from))))) && clear(from, to) && !strikes_the_opening(sim, d, from, to, man.crouched, kind)
            };
            if let Some(to) = room::aim_point(d, eye, through) {
                return aimed(eye_for(to, lean), to, lean);
            }
        }
    }
    let to = room::aim_point(d, upright, clear).unwrap_or([d.centre[0], upright[1], d.centre[2]]);
    aimed(upright, to, 0)
}

/// How far out from the doorway's plane the thrower stands at the least: in it, beside the frame, he throws along the wall
const THROW_BACK: f32 = 30.0;

/// Whether a man's grenade that went from `was` to `now` passed through the opening `d`, from its near side
fn crosses(d: &Doorway, was: V3, now: V3) -> bool {
    let (a, b) = (d.depth(was), d.depth(now));
    a <= 0.0 && b > 0.0 && d.across(std::array::from_fn(|i| was[i] + (now[i] - was[i]) * (-a / (b - a)))).abs() <= d.width * 0.5
}

/// The softer throws an elite team tries, as shares of a full charge: they land nearer the doorway
const SOFTER: [f32; 3] = [0.65, 0.45, 0.3];

/// The other points across a doorway a frag is aimed at, as shares of half its width from its middle
const FAN: [f32; 6] = [-0.8, -0.5, -0.25, 0.25, 0.5, 0.8];

/// Where else the thrower may stand to throw: the places the stack already uses on the team's side, and each of them
/// and his own a step further out from the frame, his side of the doorway first
fn throw_places(sim: &Sim, d: &Doorway, spots: &[Spot], thrower: usize) -> Vec<V3> {
    let feet = sim.players[thrower].player.pos;
    let own = spots.iter().find(|s| s.slot == thrower).map_or(feet, |s| s.at);
    let side = d.across(own) >= 0.0;
    let mut used: Vec<V3> = std::iter::once(own).chain(spots.iter().filter(|s| s.slot != thrower).map(|s| s.at)).filter(|&p| d.depth(p) < 0.0).collect();
    used.sort_by_key(|&p| (d.across(p) >= 0.0) != side);
    let out = |p: V3| [p[0] + d.normal[0] * room::STACK_OUT, p[1], p[2] + d.normal[2] * room::STACK_OUT];
    used.into_iter().flat_map(|p| [Some(p), spot_floor(sim, out(p))]).flatten().collect()
}

/// How far back from the doorway and how far to each side of its middle the places beside the frame are
const BESIDE_BACK: [f32; 2] = [75.0, 100.0];
const BESIDE_OUT: [f32; 4] = [100.0, 125.0, 150.0, 175.0];

/// Places beside the frame, out of the doorway's line, that the thrower may walk to (`walks`), his side of the doorway
/// first: looked at only when no throw goes in from the places the stack uses (`throw_places`)
fn beside_places<'a>(sim: &'a Sim, d: &'a Doorway, thrower: usize, walks: impl Fn(V3) -> bool + 'a) -> impl Iterator<Item = V3> + 'a {
    let side = if d.across(sim.players[thrower].player.pos) >= 0.0 { 1.0 } else { -1.0 };
    [side, -side].into_iter().flat_map(|side| BESIDE_BACK.into_iter().flat_map(move |back| BESIDE_OUT.into_iter().map(move |out| (back, out * side)))).filter_map(move |(back, across)| {
        let p = d.inside(-back);
        spot_floor(sim, [p[0] + d.along[0] * across, p[1], p[2] + d.along[2] * across]).filter(|&p| walks(p))
    })
}

/// Whether the walk grid `nav` has a way from `from` to `to`; without a grid no way is known
fn grid_walks(sim: &Sim, nav: Option<&Navigation>, from: V3, to: V3) -> bool {
    nav.is_some_and(|n| n.grid.path(&sim.world, from, &sim.standing_rooms(from, None).0, to, &sim.standing_rooms(to, None).0, &[]).is_some())
}

/// The teammates of `thrower` a frag could hurt: each with his eye
fn frag_mates(sim: &Sim, thrower: usize) -> Vec<(usize, V3)> {
    (0..sim.players.len()).filter(|&i| i != thrower && sim.players[i].active && alive(sim, i)).map(|i| (i, sim.eye(i))).collect()
}

/// Why a frag to land at `landing` is called off: a teammate is near there. None: it may be thrown.
/// `mates`: the point each man is measured at; `clear`: whether the line from the landing point to such a point is clear
fn frag_too_near(sim: &Sim, thrower: usize, mates: &[(usize, V3)], landing: V3, clear: impl Fn(V3, V3) -> bool) -> Option<String> {
    let points: Vec<V3> = mates.iter().map(|m| m.1).collect();
    // A real frag keeps a teammate with a clear line out of all its reach
    let near = if sim.real_frags_on() { sim.frag_reach_units() } else { room::FRAG_CLEAR_NEAR };
    room::frag_unsafe(landing, &points, near, clear).then(|| {
        let (near, off) = mates.iter().map(|&(i, e)| (i, dist3(e, landing))).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((thrower, 0.0));
        let at = landing.map(|v| v.round());
        format!("the frag was called off: slot {near} is {off:.0} from where it would land, {at:?}")
    })
}

/// The floor area of the floor map the man `slot` stands in
fn map_area(sim: &Sim, slot: usize) -> Option<(usize, usize)> {
    sim.sht.as_ref()?.area_of(sim.players[slot].player.pos)
}

/// The stock team's test of a frag to land at `landing`, the original's: a man of the thrower's own team, the thrower
/// among them, stands near there while the line from the thrower to it is clear of the floor map's walls, or stands
/// very near whatever is between
fn own_team_frag_bars(sim: &Sim, thrower: usize, team: &[usize], landing: V3) -> Option<String> {
    let men: Vec<(usize, V3)> = team.iter().filter(|&&i| alive(sim, i)).map(|&i| (i, sim.players[i].player.pos)).collect();
    let feet = sim.players[thrower].player.pos;
    let open = sim.sht.as_ref().zip(map_area(sim, thrower)).is_none_or(|(sht, area)| crate::sim::sweep::wall_line(sht, area, feet, landing).is_none());
    frag_too_near(sim, thrower, &men, landing, |_, _| open)
}

/// Where an elite team takes a frag thrown from `eye` level at `at` to come to
fn frag_line_end(sim: &Sim, eye: V3, at: V3) -> V3 {
    room::frag_landing(eye, at, |from, dir, len| sim.world.raycast_hit(from, dir, len).map(|h| (h.dist, h.normal)))
}

/// Where the original has the stock team's frag come to: at the thrower's own standing height, the line from over
/// his place turned off the floor map's walls
fn own_team_frag_line_end(sim: &Sim, thrower: usize, eye: V3, at: V3) -> V3 {
    let height = sim.players[thrower].player.pos[1];
    let area = std::cell::Cell::new(map_area(sim, thrower));
    room::frag_landing([eye[0], height, eye[2]], [at[0], height, at[2]], |from, dir, len| {
        let to = [from[0] + dir[0] * len, from[1], from[2] + dir[2] * len];
        let hit = crate::sim::sweep::wall_line(sim.sht.as_ref()?, area.get()?, from, to)?;
        // The next piece starts in the area of the wall it turned off
        area.set(Some(hit.area));
        Some((hit.dist, [hit.normal[0], 0.0, hit.normal[1]]))
    })
}

fn frag_would_hurt_words((hurt, at): (usize, V3)) -> String {
    let at = at.map(|v| v.round());
    format!("the frag was called off: it would hurt slot {hurt} where it bursts, {at:?}")
}

/// Why a frag thrown by `thrower`, standing at `feet` with his eye at `eye`, level at `at`, is called off: a teammate is
/// near where it would land, or the throw as it flies would hurt a teammate. None: it may be thrown.
fn frag_bars(sim: &Sim, thrower: usize, eye: V3, at: V3, feet: V3) -> Option<String> {
    let landing = frag_line_end(sim, eye, at);
    if let Some(why) = frag_too_near(sim, thrower, &frag_mates(sim, thrower), landing, |a, b| grenade_clear(sim, a, b)) {
        return Some(why);
    }
    // Added to the line test above: the throw as it flies, its spread allowed for, hurts no teammate where it
    // bursts
    sim.blast_rules.then(|| frag_would_hurt(sim, thrower, eye, at, feet)).flatten().map(frag_would_hurt_words)
}

/// The first man a frag thrown now by `thrower` (see `frag_bursts`) would hurt, himself (standing at `feet`) included,
/// and where it bursts
pub(super) fn frag_would_hurt(sim: &Sim, thrower: usize, eye: V3, at: V3, feet: V3) -> Option<(usize, V3)> {
    frag_hurt_at(sim, thrower, &frag_bursts(sim, thrower, eye, at, room::THROW_POWER), feet)
}

fn frag_hurt_at(sim: &Sim, thrower: usize, bursts: &[V3], feet: V3) -> Option<(usize, V3)> {
    let record = sim.players[thrower].grenade_label().map_or("Grenade".to_string(), |_| sim.players[thrower].gear.def().class_name().to_string());
    bursts.iter().find_map(|&burst| {
        (0..sim.players.len())
            .find(|&i| sim.players[i].active && alive(sim, i) && sim.frag_endangers(&record, burst, thrower, i, if i == thrower { feet } else { sim.players[i].player.pos }))
            .map(|i| (i, burst))
    })
}

/// The ways a frag thrown by `thrower` from `eye` level at `at` may leave his hand: true, and as far off as his spread
/// goes to each side, above and below; none where he aims at his own eye
fn frag_ways(sim: &Sim, thrower: usize, eye: V3, at: V3) -> impl Iterator<Item = V3> {
    let way = sub(at, eye);
    let l = length(way);
    let look = way.map(|v| v / l.max(1.0));
    let wide = sim.players[thrower].aim.throw([0.0; 3]).0.atan();
    let quarter = std::f32::consts::FRAC_PI_2;
    (l >= 1.0).then(|| std::iter::once(look).chain((0..4).map(move |k| crate::sim::deflect(look, wide, k as f32 * quarter)))).into_iter().flatten()
}

/// Where a frag thrown now by `thrower` from `eye` level at `at`, let go at `power`, bursts, flown as the throw flies it
/// (`frag_ways`)
pub(super) fn frag_bursts(sim: &Sim, thrower: usize, eye: V3, at: V3, power: f32) -> Vec<V3> {
    let p = &sim.players[thrower];
    let fuse = grenade::original_fuse_of(None);
    frag_ways(sim, thrower, eye, at).map(|d| crate::sim::lob::flight_original(&sim.world, eye, d, power, fuse, p.player.crouched).0).collect()
}

/// Where the eye of the thrower is as a throw aimed by `aim` leaves his hand
fn thrown_from(sim: &Sim, thrower: usize, aim: &Aim) -> V3 {
    if aim.lean == 0 { sim.eye(thrower) } else { eye_leaned(sim, thrower, aim.yaw, aim.lean) }
}

/// The eye of player `slot`, leant all the way out to the side `lean` (-1 left, 1 right) and facing `yaw`
fn eye_leaned(sim: &Sim, slot: usize, yaw: f32, lean: i8) -> V3 {
    let man = sim.players[slot].player;
    sim.eye_at(man.pos, man.crouched, Some(Peek::held(lean > 0, man.crouched)), crate::sim::quantize(yaw))
}

/// Whether a grenade of `kind` thrown from `eye` level at `at` strikes the opening `d` or what stands in front of it
fn strikes_the_opening(sim: &Sim, d: &Doorway, eye: V3, at: V3, crouched: bool, kind: Grenade) -> bool {
    let way = sub(at, eye);
    let l = length(way);
    if l < 1.0 {
        return false;
    }
    let mut g = grenade::Grenade::by_hand(eye, way.map(|v| v / l), room::THROW_POWER, crouched);
    let (mut rolling, men) = (false, |_: V3, _: V3, _: f32| None);
    let gives = |gi: usize, speed: f32| sim.panes.get(gi).is_some_and(|p| grenade::glass_gives(p.kind, speed));
    let mut flight = grenade::Flight { rolling: &mut rolling, gives: &gives, stops: false, touched: false, men: &men, rng: None, turn: None };
    let fuse = if kind == Grenade::Flashbang { grenade::ORIGINAL_FLASH_FUSE } else { grenade::ORIGINAL_FRAG_FUSE };
    let (bounces, _) = g.fly_original(fuse, &sim.world, true, &mut flight);
    // What faces along the doorway is its own as far in as its leaf reaches, standing open: further in it is the room's
    bounces.iter().any(|b| {
        let dot = |u: V3| b.normal[0] * u[0] + b.normal[2] * u[2];
        let (side, front) = (dot(d.along).abs(), dot(d.normal).abs());
        d.across(b.point).abs() <= d.width * 0.5 + grenade::RADIUS && ((side > front && d.depth(b.point) <= d.width) || (d.depth(b.point) <= 0.0 && front > b.normal[1].abs()))
    })
}

/// How far across `at` is from the doorway whose middle is `centre`, when a room step at `at` can mean it
pub(crate) fn step_reaches(centre: V3, at: V3) -> Option<f32> {
    let f = flat(centre, at);
    (f <= room::DOORWAY_NEAR && (centre[1] - at[1]).abs() < 250.0).then_some(f)
}

/// Every doorway of the level a room step can mean: each portal that is one, and each door that stands in none; with
/// the doors in it
fn doorways(sim: &Sim) -> impl Iterator<Item = (Doorway, Vec<usize>)> + '_ {
    let portals = (0..sim.level.portals().len()).filter_map(move |portal| {
        let doors = sim.doors.iter().enumerate().filter(|(_, x)| x.portal == Some(portal)).map(|(i, _)| i).collect();
        Some((portal_doorway(sim, portal)?, doors))
    });
    let leaves = (0..sim.doors.len()).filter(move |&i| sim.doors[i].portal.is_none()).filter_map(move |i| Some((leaf_doorway(sim, i)?, vec![i])));
    portals.chain(leaves)
}

/// The doorway a room step at `at` means, as the original finds it: the nearest portal of the level that is a doorway, or door that stands in none; with
/// the doors in it, and its normal toward `team`
fn doorway_near(sim: &Sim, at: V3, team: V3) -> Option<(Doorway, Vec<usize>)> {
    let mut best: Option<(f32, Doorway, Vec<usize>)> = None;
    for (d, doors) in doorways(sim) {
        if let Some(f) = step_reaches(d.centre, at) {
            if best.as_ref().is_none_or(|b| f < b.0) {
                best = Some((f, d, doors));
            }
        }
    }
    best.map(|(_, d, doors)| (d.toward(team), doors))
}

/// How high above its floor a look still passes through a doorway, and how short of the doorway a face the look meets
/// still counts as in it (its own leaf, shut)
const LOOK_HIGH: f32 = 300.0;
const LOOK_LEAF: f32 = 60.0;
/// How far along the look a doorway he looks through is sought
const LOOK_THROUGH: f32 = 3000.0;

/// par+: rainbow_ai
/// The first doorway the look from `eye` along `dir` passes through on its way to a point beyond it, as far as `reach`:
/// its middle. A doorway behind a wall is not seen, so none.
fn doorway_looked_through(sim: &Sim, eye: V3, dir: V3, reach: f32) -> Option<V3> {
    let seen = sim.world.raycast_hit(eye, dir, reach).map_or(reach, |h| h.dist);
    doorways(sim)
        .filter_map(|(d, _)| {
            // Faced from the side the eye is on: its normal toward him
            let d = d.toward(eye);
            let out = -d.depth(eye);
            let closing = -(dir[0] * d.normal[0] + dir[2] * d.normal[2]);
            if out <= 0.0 || closing <= 0.0 {
                return None;
            }
            let t = out / closing;
            let q: V3 = std::array::from_fn(|k| eye[k] + dir[k] * t);
            let through = t <= seen + LOOK_LEAF && d.across(q).abs() <= d.width * 0.5 && q[1] >= d.centre[1] - LOOK_LEAF && q[1] <= d.centre[1] + LOOK_HIGH;
            through.then_some((t, d.centre))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, centre)| centre)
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
    match sim.world.look_hit(from, dir, len) {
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

/// The rounds of `slot`'s primary gun (the first it carries) when that is a shotgun: those in it, and the spare ones
/// outside it
fn shotgun_shells(sim: &Sim, slot: usize) -> Option<(u32, u32)> {
    let p = &sim.players[slot];
    let h = p.arms.held.first().filter(|h| h.weapon.reload_class.eq_ignore_ascii_case("shotgun"))?;
    Some(if p.arms.current == 0 { (p.ammo, p.reserve) } else { (h.ammo, h.reserve) })
}

/// The one of `men` with the most of a skill, the first in file among equals
fn ablest(sim: &Sim, men: impl IntoIterator<Item = usize>, skill: impl Fn(&PlayerState) -> f32) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for slot in men {
        let has = skill(&sim.players[slot]);
        if best.is_none_or(|b| has > b.1) {
            best = Some((slot, has));
        }
    }
    best.map(|b| b.0)
}

/// Puts first the leaf of a doorway a shot can open: a shut one that is not automatic. Whether there is one
fn shot_leaf_first(sim: &Sim, doors: &mut [usize]) -> bool {
    let takes = |&i: &usize| door_is_shut(sim, i) && !(sim.auto_doors && sim.doors[i].auto) && !sim.door_gone(i) && !sim.gadgets.blown.contains(&i);
    let found = doors.iter().position(takes);
    if let Some(k) = found {
        doors.rotate_left(k);
    }
    found.is_some()
}

/// Where a round for a door's lock is aimed: the latch, else the leaf's middle
fn lock_point(sim: &Sim, door: usize) -> V3 {
    sim.knobs.get(door).copied().flatten().map_or_else(|| sim.doors[door].center(0.0), |(lo, hi)| sim.doors[door].place(std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5), 0.0))
}

/// Who shoots a lock: the best at demolitions, the first in file among equals, of the members whose primary gun is a
/// shotgun with spare shells; one with no skill at demolitions never. With no such man the door is opened as a door is
pub(super) fn lock_shooter(sim: &Sim, up: &[usize]) -> Option<usize> {
    let able = |s: &usize| shotgun_shells(sim, *s).is_some_and(|(_, spare)| spare > 0) && sim.players[*s].demolitions > 0.0;
    ablest(sim, up.iter().copied().filter(able), |p| p.demolitions)
}

/// Whether a man standing at `feet` is within `radius` of the line from `eye` to `aim`
fn on_line(feet: V3, eye: V3, aim: V3, radius: f32) -> bool {
    let d = sub(aim, eye);
    let dist = length(d);
    dist >= 1.0 && [20.0, 90.0, 150.0].into_iter().any(|up| {
        let q = sub([feet[0], feet[1] + up, feet[2]], eye);
        let along = (q[0] * d[0] + q[1] * d[1] + q[2] * d[2]) / dist;
        // (one beside him or behind is not on it)
        along > 0.0 && along < dist && length(sub(q, d.map(|v| v * along / dist))) < radius
    })
}

/// Whether the round `slot` would fire with the keys of `script` could hit a person: a friend or a hostage anywhere in the
/// gun's spread or pressed against him (`lock_round_endangers`), or a terrorist on the line to the lock
fn person_in_the_way(sim: &Sim, script: &Script, eye: V3, aim: V3) -> bool {
    let input = super::script_input(&Script { fire: true, ..*script }, &Input::default(), None, sim.players[script.slot].player.crouched);
    super::elite::lock_round_endangers(sim, script.slot, &input)
        || sim.npcs.iter().any(|n| n.mind.is_some() && !n.removed && n.health.hp > 0.0 && on_line([n.pos[0], n.floor, n.pos[2]], eye, aim, super::FRIEND_RADIUS))
}

/// Whether a round from `eye` can come to the door's latch: nothing solid short of it (a door with no latch: taken so)
fn latch_in_line(sim: &Sim, door: usize, eye: V3, latch: V3) -> bool {
    let to = sub(latch, eye);
    let away = length(to).max(1.0);
    let dir = to.map(|v| v / away);
    let Some(wall) = sim.world.raycast_hit(eye, dir, away).map(|h| h.dist) else { return true };
    let Some(knob) = sim.knobs.get(door).copied().flatten() else { return true };
    crate::door::through_knob(&sim.doors[door], knob, eye, dir, 1.0).is_some_and(|t| t <= wall + 1.0)
}

/// The shooting of a lock under way (`Squad::shoot_lock`)
#[derive(Clone, Debug, Default)]
struct LockShot {
    /// The leaf all of this is about
    door: Option<usize>,
    /// Since when a person has been in his way with him in his place
    blocked: Option<f32>,
    /// The men who could get no shot at it in time
    spent: Vec<usize>,
    /// While the team gathers: each man still short, the nearest he has come to the leader, and when
    lags: Vec<(usize, f32, f32)>,
    /// Those who got no nearer: waited for no longer
    left_behind: Vec<usize>,
    /// Where the shooter goes
    at: Option<V3>,
    /// Whether that is the place by the latch rather than the step's point
    by_latch: bool,
    /// The rounds in his gun a tick ago: one gone with the door still shut was a miss
    loaded: u32,
    /// The nearest he has come to it, and when: one who gets no further is stuck
    headway: (f32, f32),
    /// Where the others stand meanwhile
    stays: Vec<Spot>,
    /// No one can shoot this one: it is opened by hand
    by_hand: bool,
}

/// What a tick of the shooting came to
enum Shot {
    Going,
    Ended(&'static str, String),
    /// No one can do it
    Nobody,
}

/// How many breaching charges `slot` carries
fn charges(sim: &Sim, slot: usize) -> u32 {
    // One with a device out cannot set another
    let kind = crate::equipment::ItemKind::Charge(crate::equipment::ChargeKind::Breaching);
    sim.gadgets.loadout_of(slot).map_or(0, |l| l.items.iter().filter(|i| i.def.kind == kind && i.out.is_none()).map(|i| i.left).sum())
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
                    team.queue.push_back(Queued { step: other.clone(), order: false, search: false });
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

    /// Set the team's mode, or its speed, to this one, as the orders page's buttons do: under no
    /// hold-off
    pub fn set_mode(&mut self, mode: RoeMode) -> String {
        self.team.mode = mode;
        format!("Mode: {}", mode_name(mode))
    }

    pub fn set_speed(&mut self, speed: RoeSpeed) -> String {
        self.team.speed = speed;
        format!("Speed: {}", speed_name(speed))
    }

    /// Whether the team is waiting for those behind the leader to close up
    pub fn regrouping(&self) -> bool {
        self.team.regroup.is_some()
    }

    /// Cycle the team's speed (see `next_speed` for `original`), under the same hold-off
    pub fn cycle_speed(&mut self, now: f32, original: bool) -> String {
        if now < self.roe_ready {
            return "Wait".to_string();
        }
        self.roe_ready = now + ROE_COOLDOWN;
        let was = self.team.speed;
        self.team.speed = next_speed(was, original);
        // The key's wrap from blitz round to cautious starts the cautious walk's count again
        if was == RoeSpeed::Blitz && self.team.speed == RoeSpeed::Cautious {
            self.team.cautious_walked = 0.0;
        }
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

    /// Whether the team is walking a leg of its plan, on the plan's own order: not the player's go,
    /// hold, regroup or call back, not a wait for a go code, a door on the way, a search or a room
    /// being cleared
    pub(super) fn plan_leg_under_way(&self, sim: &Sim) -> bool {
        self.team.cur.as_ref().is_some_and(|r| !r.item.order && matches!(r.item.step, Step::MoveTo { .. }) && r.leg_door.is_none() && r.entry_clear.is_none())
            && !self.team.player_sent
            && self.team.owns_order
            && self.team.search.is_none()
            && self.team.regroup.is_none()
            && sim.time >= self.hurry_until
            && matches!(self.order, Order::Go { reached: false, .. })
    }

    /// Put the step under way back at the front of the queue if the plan gave it, and let go of the order
    pub(super) fn pause_plan(&mut self) {
        self.team.set_out = None;
        self.team.regroup = None;
        if self.team.cur.as_ref().is_some_and(|r| !r.item.order) {
            let r = self.team.cur.take().unwrap();
            self.team.queue.push_front(r.into_item());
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

    /// par+: rainbow_ai
    /// Hold a breached room behind the doorway `door` at `spots` until the player comes in or gives an order
    pub(super) fn hold_room(&mut self, sim: &Sim, spots: Vec<Spot>, door: Doorway, room: u32) {
        self.team.held_door = Some(door);
        self.team.held_room = room;
        // With no tick between the entry's spots and these
        self.spots.extend(spots.iter().filter(|s| alive(sim, s.slot)).copied());
        self.team.held = spots;
    }

    /// par+: rainbow_ai
    /// Gives up the room order under way for another: it does not come back
    fn drop_room_order(&mut self, sim: &Sim, by: &str) {
        if self.ai != RainbowAi::Elite {
            return;
        }
        if let Some(r) = self.team.cur.take_if(|r| r.item.order && matches!(r.item.step, Step::GrenadeRoom { .. } | Step::BreachDoor { .. })) {
            let detail = format!("replaced by the order {by}");
            if let Some(why) = called_off_words(&r.item.step, &detail) {
                also_tell(&mut self.called_off, why);
            }
            self.say(sim, "skipped", &r.item.step, detail);
            self.end_entry();
        }
    }

    /// par+: rainbow_ai
    /// Whether the flashbang order under way may still throw a flashbang
    pub(super) fn flash_may_follow(&self, sim: &Sim) -> bool {
        self.team.cur.as_ref().is_some_and(|r| {
            let flash = matches!(r.item.step, Step::GrenadeRoom { grenade: Grenade::Flashbang, .. });
            let thrown_for_good = r.released.is_some() && (r.retried || r.went_in(sim));
            flash && self.throw_checked(sim, r) && !thrown_for_good
        })
    }

    /// par+: rainbow_ai
    /// Whether living player `h` is in the held room: by the room he stands in and its floor; where the level has no
    /// rooms there, past the doorway on its floor
    fn in_held_room(&self, sim: &Sim, h: usize) -> bool {
        let Some(door) = self.team.held_door.filter(|_| alive(sim, h)) else { return false };
        let feet = sim.players[h].player.pos;
        if (feet[1] - door.centre[1]).abs() > HELD_FLOOR {
            return false;
        }
        let rooms = sim.standing_rooms(feet, None).0;
        if rooms.is_empty() {
            return door.depth(feet) > 0.0 && flat(feet, door.centre) < ROOM_HOLD_NEAR;
        }
        // Where the doorway parts no rooms, its near side is not in the room
        let one_room = sim.standing_rooms(door.inside(-HIT_RADIUS), None).0.contains(&self.team.held_room);
        rooms.contains(&self.team.held_room) && (!one_room || door.depth(feet) > 0.0)
    }

    /// par+: rainbow_ai
    /// The points the team's plan has it walk next: where its leader is sent, the leg's point, and
    /// the waypoints after it up to the first step that is no walking. Only a walk under way looks
    /// ahead: a team that waits, holds a post or keeps to the player looks at nothing
    pub(super) fn points_ahead(&self) -> Vec<V3> {
        let Some(Step::MoveTo { at, .. }) = self.team.current().filter(|_| !self.team.follow) else { return Vec::new() };
        let mut out = Vec::new();
        if let Order::Go { point, .. } = self.order {
            out.push(point);
        }
        out.push(*at);
        for q in &self.team.queue {
            match q.step {
                Step::MoveTo { at, .. } => out.push(at),
                Step::Mode(_) | Step::Speed(_) => {}
                _ => break,
            }
        }
        out
    }

    /// Put an order at the head of the queue, as the original does: the step under way goes back
    /// behind it to start again, and the plan carries on after
    pub fn push_front(&mut self, step: Step) {
        if let Some(r) = self.team.cur.take() {
            self.team.queue.push_front(r.into_item());
        }
        self.scripts.clear();
        self.team.queue.push_front(Queued { step, order: true, search: false });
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

    /// Whether the leader is made to run and to crouch when he is moving on the executor's orders, by his team's
    /// mode and speed
    pub(super) fn forced_gait(&self) -> Option<(bool, bool)> {
        ((self.team.owns_order || self.team.search.is_some()) && matches!(self.order, Order::Go { .. }))
            .then(|| crate::sim::original_ai::gait_original(self.team.mode, self.team.speed))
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
        // As the step's own words are shown
        let busy = self.team.search.is_some() || self.team.regroup.is_some() || self.team.cur.as_ref().is_some_and(|r| r.leg_door.is_some());
        let hold = at_step.filter(|_| !busy).and_then(|s| self.team.hold_word(s, sim.time));
        let at = self.up(sim).first().map(|&s| sim.players[s].player.pos);
        TeamLine { number: self.team.number, player: human.is_some(), up, total, step, action, caption, hold, mode: self.team.mode, speed: self.team.speed, left: self.team.queue.len(), at }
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
        if self.team.regroup.is_some() {
            return Some((STACKING_KEY, None));
        }
        if let Some(d) = self.team.cur.as_ref().and_then(|r| r.leg_door) {
            return Some((if d.gathered { OPENING_KEY } else { STACKING_KEY }, None));
        }
        if at_step.is_none() && self.walking() {
            return caption_for(Some(&Step::Speed(self.team.speed)), true, self.team.mode);
        }
        caption_for(at_step, self.team.queue.is_empty(), self.team.mode)
    }

    fn describe(&self, sim: &Sim, out: bool) -> (String, String) {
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
                    Step::WaitFor { code } => self.team.hold_word(&r.item.step, sim.time).unwrap_or_else(|| format!("WAIT-{}", ["A", "B", "C", "D"].get(*code as usize).copied().unwrap_or("?"))),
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
            let line = |k: usize| TeamLine { player: k == at, ..self.others[k].line(sim, self.others[k].led) };
            return std::iter::once(at).chain((0..self.others.len()).filter(|&k| k != at)).map(line).collect();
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
        self.team.early_codes = self.ai != RainbowAi::Original;
        self.team.player_man = human;
        self.scripts.clear();
        self.go_straight = None;
        self.spots.clear();
        self.throw_smoke(sim);
        self.halt_spots(sim);
        let up = self.up(sim);
        // The player leads the team: its plan goes on as he walks it, whatever the team does (it has
        // fallen, holds, or runs an order of his), but for a step of the plan's own under way
        if let (Some(h), true, false) = (human, self.team.follow, self.team.cur.as_ref().is_some_and(|r| !r.item.order)) {
            let feet = sim.players[h].player.pos;
            if sim.plan_execution {
                self.team.count_walk(sim.time, h, feet);
            }
            let chain: Vec<usize> = std::iter::once(h).chain(up.iter().copied()).collect();
            let gathered = self.team.regroup.is_some() && self.regroup_gathered(sim, &chain);
            let look_in = REGROUP_LOOK_FIRST.0 + (REGROUP_LOOK_FIRST.1 - REGROUP_LOOK_FIRST.0) * look_draw(self.seed, sim, 0, 0x7e60_0001);
            let handed = self.team.player_cursor_with(feet, &codes, sim.time, sim.plan_execution, gathered, look_in);
            if !up.is_empty() {
                handed.into_iter().rev().for_each(|step| self.push_front(step));
            }
        }
        // The stock team's step waits while a man of it runs from a grenade: what he had in hand is put away, and a step
        // that had not let its grenade go is taken up anew
        if up.iter().any(|&s| self.members.iter().any(|m| m.slot == s && (m.shun.is_some() || m.refuge.is_some_and(|r| r.grenade)))) {
            if let Some(slot) = self.team.winding.take() {
                sim.disarm_entry(&[slot], &[]);
            }
            let now = sim.time;
            if let Some(r) = self.team.cur.as_mut().filter(|r| r.released.is_none() && !matches!(r.stage, Stage::Go | Stage::After)) {
                r.start_over_after_fight(now);
            }
            return;
        }
        // A grenade wound up for a step that is held or gone is put away, never let go; the step starts over
        if let Some(slot) = self.team.winding {
            if self.order == Order::Hold || self.team.cur.as_ref().is_none_or(|r| r.winding != Some(slot)) {
                sim.disarm_entry(&[slot], &[]);
                self.team.winding = None;
                if let Some(r) = self.team.cur.as_mut().filter(|r| r.winding == Some(slot)) {
                    r.start_over(sim.time);
                }
            }
        }
        if up.is_empty() {
            return;
        }
        if sim.original_brain && self.team.search.is_none() {
            let chain: Vec<usize> = human.into_iter().chain(up.iter().copied()).collect();
            self.followers_open_doors(sim, &chain);
        }
        self.back_off_followers(sim, &up);
        // Held in place, nothing goes on
        if self.order == Order::Hold {
            // A post's own rules run on. Nobody walks while held: only a man already on his spot keeps it
            let had = self.spots.len();
            if let Some(h) = human {
                self.man_players_post(sim, h, &up);
            }
            self.held_post(sim, &up, &codes);
            let new = self.spots.split_off(had);
            self.spots.extend(new.into_iter().filter(|s| flat(sim.players[s.slot].player.pos, s.at) <= SNIPE_PLACED));
            if self.ai == RainbowAi::Original {
                self.held_wait(sim, &up, &codes);
                self.held_breach(sim, &up, &codes);
            }
            return;
        }
        // A team that is searching runs no plan and sends itself nowhere: its search gives the
        // orders, and a step of its own begins only when the search itself puts one in front
        // A plan's search ends on its go code, its time, its quiet or its meeting point
        if let Some((code, began, set_out)) = self.team.search.as_ref().and_then(|s| Some((s.until.filter(|&c| c != -1)?, s.began, s.set_out))) {
            if self.team.search_may_go(&codes, code, sim.time, began, set_out, sim.plan_execution) {
                self.finish_search(sim, "trigger", false, false);
            }
        }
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
            let near = match self.team.held_door {
                // With no player to wait for there is nothing to hold a breached room for
                Some(_) => human.is_none_or(|h| self.in_held_room(sim, h)),
                None => human.is_some_and(|h| flat(sim.players[h].player.pos, self.team.held_at) < ROOM_HOLD_NEAR),
            };
            if near || self.team.cur.is_some() || self.team.queue.front().is_some_and(|q| q.order || !self.team.follow) {
                self.team.held.clear();
            } else {
                let held: Vec<Spot> = self.team.held.iter().filter(|s| alive(sim, s.slot)).copied().collect();
                self.spots.extend(held);
            }
        }
        match human {
            Some(h) => self.man_players_post(sim, h, &up),
            None => self.team.at_post = None,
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
                    self.team.winding = r.winding;
                    self.team.cur = Some(r);
                    self.team.event_point = None;
                    break;
                }
                Flow::Done(what, detail) => self.finish_step(sim, &up, r, what, detail),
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

    /// The step `r` has ended as `what`, in a hold or out of one
    fn finish_step(&mut self, sim: &mut Sim, up: &[usize], r: Running, what: &'static str, detail: String) {
        let step = r.item.step.clone();
        // So is one the step ends with
        if let Some(slot) = r.winding {
            sim.disarm_entry(&[slot], &[]);
        }
        self.team.winding = None;
        self.team.finished += 1;
        // The next wait is one the team sets out for from here
        if matches!(step, Step::WaitFor { .. } | Step::Cover { .. } | Step::Defend { .. } | Step::Snipe { .. } | Step::GrenadeRoom { .. } | Step::BreachDoor { .. }) {
            (self.team.set_out, self.team.held_from) = (None, None);
        }
        self.team.player_sent = false;
        // Par+: the rainbow_ai setting. A grenade order that came to nothing is said once on the radio, by a
        // man on his feet, and the log says which doorway, how it stands and what comes next
        let nothing = what == "skipped" || detail.contains("enters without");
        let mut detail = detail;
        if self.ai == RainbowAi::Elite && nothing && matches!(step, Step::GrenadeRoom { .. }) && !r.item.search {
            if let Some(s) = r.thrower.filter(|&s| up.contains(&s) && alive(sim, s)).or_else(|| up.iter().copied().find(|&s| alive(sim, s))) {
                self.say_cant(sim.time, s);
            }
            if let Some(d) = r.doorway {
                let shut = !r.doors.is_empty() && r.doors.iter().all(|&i| crate::door::counts_shut(&sim.door_states[i]) && !sim.door_states[i].opening);
                let names: Vec<&str> = r.doors.iter().map(|&i| sim.doors[i].name.as_str()).collect();
                let (how, next) = if shut { ("shut", "the team follows again") } else { ("open", "the team goes in carefully") };
                detail = format!("{detail} (doorway {names:?} at {:?}, {how}: {next})", d.centre.map(|v| v.round()));
            }
        }
        if self.ai == RainbowAi::Elite && what == "skipped" && r.item.order && !r.item.search {
            if let Some(why) = called_off_words(&step, &detail) {
                also_tell(&mut self.called_off, why);
            }
        }
        self.say(sim, what, &step, detail);
        self.scripts.clear();
        self.spots.clear();
        // Ours, a setting: after a room order of the player's that was carried out, the
        // team goes into the room (the original's step ends here)
        if let (true, true, "done", Some(d)) = (r.item.order, self.room_entry_on(), what, r.doorway) {
            // A plan's own clear of that room may be next
            let cleared = self.team.queue.front().is_some_and(|q| matches!(Extra::of(&q.step), Some(Extra::Clear { .. })));
            if !cleared && matches!(step, Step::GrenadeRoom { .. } | Step::BreachDoor { .. }) {
                let at = d.inside(room::CLEAR_REACH);
                self.team.queue.push_front(Queued { step: Step::ClearRoom { at }, order: true, search: r.item.search });
            }
        }
        // and holds it till the player comes, rather than walk back out to them
        if let (true, Some(_), Step::ClearRoom { at }) = (r.item.order, self.team.player_man, &step) {
            self.team.held_door = None;
            self.team.held = r.spots.clone();
            self.team.held_at = *at;
            self.spots.extend(r.spots.iter().copied());
        }
    }

    /// A plan's MoveTo leg as the original walks it: the point is reached within `LEG_REACHED`, or passed
    /// (`leg_arrived`); a point by a wall is moved off it (`off_the_walls`); one with no MoveTo to walk on to is done
    /// within a body's radius and `LEG_REACHED` more; near it, with a MoveTo next whose way from the point is clear, the corner is cut
    /// (`corner_cut`), the leader steering at a point along that way when the floor is there and his own way to it is
    /// clear; where that way is blocked the point is done, and the way round to the next one (`way_round`) is walked in its
    /// place, or the point is dropped when there is none; a point with no way to it is dropped; no clock gives a leg up.
    /// `at`: the point as its file has it; `moves_on`: the step after the point is the team's next (else the point is the
    /// walk to a post)
    fn plan_leg(&mut self, sim: &mut Sim, up: &[usize], r: &mut Running, at: V3, moves_on: bool) -> Flow {
        if moves_on && let Some((_, points)) = self.team.way_on.take().filter(|(to, _)| *to == at) {
            r.round = points;
        }
        let flow = self.walk_leg(sim, up, r, at, moves_on);
        // A point of the way round is done with: on to the one after it, and to the plan's own at last
        if matches!(flow, Flow::Done(..)) && r.round.pop_front().is_some() {
            (r.node, r.goal, r.routed, r.stepped_off) = (None, None, None, None);
            return Flow::Running;
        }
        flow
    }

    /// `plan_leg`'s walk to the point it goes to now: the first of the way round while there is one, else the plan's
    fn walk_leg(&mut self, sim: &mut Sim, up: &[usize], r: &mut Running, at: V3, moves_on: bool) -> Flow {
        if self.team.regroup.is_some() {
            return self.regroup_wait(sim, up);
        }
        // On the run to a place to reload, he is off his plan
        if self.members.iter().any(|m| m.slot == up[0] && m.takes_refuge()) {
            return Flow::Running;
        }
        let lead = &sim.players[up[0]];
        let me = lead.player.pos;
        // The tick the count freezes the leg itself does not move
        if self.team.count_walk(sim.time, up[0], me) {
            r.goal = None;
            self.hold_here(sim, up, None);
            return Flow::Running;
        }
        let lead = &sim.players[up[0]];
        let view = crate::net::bot::horizontal(dequantize(lead.look.0));
        let mut node = r.node.or_else(|| r.round.front().copied()).unwrap_or_else(|| plan_point(at));
        if let Some(flow) = self.door_on_leg(sim, up, r, node) {
            return flow;
        }
        // Stopped for a far terrorist he does not walk the leg, and may go out of his line: only a man
        // who really is at the point has reached it
        if self.held_by_far_stop() {
            if flat(me, node) <= LEG_REACHED {
                self.go_reach = None;
                return self.reached(sim, "done", String::new());
            }
            return Flow::Running;
        }
        // Run into a vehicle, he drops the points of his plan inside it, and walks round it by its corners as points of the
        // way there
        let lead = &mut sim.players[up[0]];
        if let Some(car) = lead.vehicle_met.take_if(|_| lead.door_met.is_none()) {
            if (moves_on || !r.round.is_empty()) && sim.in_vehicle(car, node) {
                self.go_reach = None;
                return self.reached(sim, "skipped", "in a vehicle".to_string());
            }
            let corners = crate::sim::vehicle::corners_round(&sim.world.blockers, sim.sht.as_ref(), car, me, node);
            if !corners.is_empty() {
                // Met again and again on the way round: from here afresh
                if r.round.len() > MOST_ROUND {
                    r.round.clear();
                }
                for c in corners.into_iter().rev() {
                    r.round.push_front(c);
                }
                (r.node, r.goal, r.routed, r.stepped_off) = (None, None, None, None);
                return Flow::Running;
            }
        }
        // Stuck on a way the grid has and the level's file has not, he has none: the point is dropped, and each one after it with no
        // way in the file either, until he has come away from there
        if let Some(spot) = self.members.first().and_then(|m| m.walled) {
            if flat(spot, me) > PUT_BACK_HOP {
                self.members[0].walled = None;
            } else if sim.sht.as_ref().is_some_and(|sht| crate::sim::area_path::find(sht, me, node).is_none()) {
                self.members[0].give_up_way();
                self.go_reach = None;
                return self.reached(sim, "skipped", "no way to the point".to_string());
            }
        }
        // Nearer a wall than a body can stand he first walks out to where one fits, or on the way he looks when none does
        let out = match off_the_walls(sim, me) {
            Some(q) if flat(q, me) > WALL_SLACK => Some(q),
            Some(_) => None,
            None => Some([me[0] + view[0] * LEG_PASSED, me[1], me[2] + view[2] * LEG_PASSED]),
        };
        if let Some(q) = out {
            self.go_reach = Some(0.0);
            self.go_straight = Some(false);
            self.front = yaw_of(sub(q, me));
            self.order = Order::Go { point: q, reached: false };
            return Flow::Running;
        }
        let lead = &sim.players[up[0]];
        if leg_arrived(me, [view[0], view[2]], lead.moved_speed > 0.0, node) {
            self.go_reach = None;
            return self.reached(sim, "done", String::new());
        }
        if self.members.first().is_some_and(|m| m.no_way()) {
            // By the end of a wall he sees no way anywhere: he steps on as he faces until he does, and looks again
            let blind = sim.sht.as_ref().is_some_and(|sht| crate::sim::area_path::blind(sht, me));
            // Held by fire he does not walk: the time to walk out does not run
            if self.held_by_fire() {
                if let Some(since) = r.stepped_off.as_mut().filter(|s| s.is_finite()) {
                    *since = sim.time;
                }
                return Flow::Running;
            }
            let first = r.stepped_off.is_none();
            let since = *r.stepped_off.get_or_insert(sim.time);
            if blind && sim.time - since < STEP_OFF_LIMIT {
                self.go_reach = Some(0.0);
                self.go_straight = Some(false);
                self.order = Order::Go { point: [me[0] + view[0] * LEG_PASSED, me[1], me[2] + view[2] * LEG_PASSED], reached: false };
                return Flow::Running;
            }
            self.members[0].give_up_way();
            if !first && !blind && since > f32::NEG_INFINITY {
                r.stepped_off = Some(f32::NEG_INFINITY);
                return Flow::Running;
            }
            self.go_reach = None;
            return self.reached(sim, "skipped", "no way to the point".to_string());
        }
        // (a frozen count has the wait after this point: the point after it is not the next step)
        let counted = moves_on && self.team.cautious_walked >= 0.0;
        let after = match self.team.queue.front() {
            Some(Queued { step: Step::MoveTo { at, .. }, order: false, .. }) if counted && r.round.is_empty() => Some(*at),
            _ => None,
        };
        let on_round = (counted && !r.round.is_empty()).then(|| r.round.get(1).copied().unwrap_or_else(|| plan_point(at)));
        let next = on_round.or_else(|| after.map(plan_point)).filter(|_| length(sub(me, node)) <= ROUTE_AHEAD);
        if next.is_some_and(|n| length(sub(n, node)) < 1e-3) {
            self.go_reach = None;
            return self.reached(sim, "done", String::new());
        }
        // A point nearer a wall than a body can stand is moved off it, and stays so; one the walls' pushes leave no room
        // at is passed over
        let Some(moved) = off_the_walls(sim, node) else {
            self.go_reach = None;
            return self.reached(sim, "skipped", "no room for a body at the point".to_string());
        };
        node = moved;
        if next.is_none() && flat(me, node) <= LEG_NEAR {
            self.go_reach = None;
            return self.reached(sim, "done", String::new());
        }
        if let Some(next) = next {
            let Some(next) = off_the_walls(sim, next) else {
                if r.round.len() > 1 {
                    r.round.remove(1);
                } else if r.round.pop_front().is_none() {
                    self.team.queue.pop_front();
                }
                return Flow::Running;
            };
            let clear = |a: V3, b: V3| leg_way(sim, a, b).is_some();
            if let Some(after) = after && !clear(node, next) {
                match way_round(sim, node, next) {
                    Round::Way(points) => {
                        self.team.way_on = Some((after, points));
                        self.go_reach = None;
                        return self.reached(sim, "done", "the way round to the next point".to_string());
                    }
                    Round::None => {
                        self.go_reach = None;
                        return self.reached(sim, "skipped", "no way on from the point to the next".to_string());
                    }
                    Round::Ladder => {}
                }
            }
            match corner_cut(me, node, next) {
                Cut::Next if clear(node, next) && clear(me, next) => {
                    self.go_reach = None;
                    return self.reached(sim, "done", "the corner cut".to_string());
                }
                Cut::Carrot(c) if clear(node, next) => {
                    if let Some(c) = off_the_walls(sim, c).and_then(|c| on_the_way_up(sim, me, c)).filter(|c| clear(me, *c)) {
                        node = c;
                    }
                }
                _ => {}
            }
        }
        r.node = Some(node);
        let Some(steer) = floor_of(sim, node) else {
            self.go_reach = None;
            return self.reached(sim, "skipped", "no floor at the point".to_string());
        };
        r.goal = Some(steer);
        self.go_reach = Some(LEG_REACHED);
        self.go_straight = sim.sht.as_ref().filter(|_| r.routed != Some(steer)).and_then(|_| leg_way(sim, me, steer));
        r.routed = self.go_straight.is_none().then_some(steer);
        if !matches!(self.order, Order::Go { point, reached: false } if point == steer) {
            self.front = yaw_of(sub(steer, me));
            self.order = Order::Go { point: steer, reached: false };
        }
        Flow::Running
    }

    /// The door, shut or its leaf on the way, the leader's walk ran into on a plan leg to `node`. A point in the room he stands in is dropped and the
    /// door left shut; for any other he waits where he is until his men are with him, and opens it (at assault and blitz a
    /// locked one is shot open, by one who has a shotgun). None when no door is met, or the one met is open
    fn door_on_leg(&mut self, sim: &mut Sim, up: &[usize], r: &mut Running, node: V3) -> Option<Flow> {
        let lead = up[0];
        if r.leg_door.is_none() {
            let door = sim.players[lead].door_met.filter(|&k| door_is_shut(sim, k) || door_is_moving(sim, k))?;
            if room_at(sim, sim.players[lead].player.pos).is_some_and(|here| room_at(sim, node) == Some(here)) {
                // (the run into the door is spent: the next point is dropped only if he runs into it again)
                sim.players[lead].door_met = None;
                self.go_reach = None;
                return Some(self.reached(sim, "done", format!("door {} left shut: the point is on this side", sim.doors[door].name)));
            }
            let u = look_draw(self.seed, sim, lead, 0x7e60_0003);
            (r.opener, r.lock, r.way_door_point) = (None, LockShot::default(), None);
            r.leg_door = Some(LegDoor { door, gathered: false, since: 0.0, look_at: sim.time + REGROUP_LOOK_FIRST.0 + (REGROUP_LOOK_FIRST.1 - REGROUP_LOOK_FIRST.0) * u, shot: false });
        }
        let mut d = r.leg_door?;
        if sim.door_states[d.door].open >= 1.0 {
            r.leg_door = None;
            r.doors.clear();
            return None;
        }
        let c = sim.doors[d.door].center(0.0);
        self.hold_here(sim, up, None);
        if !d.gathered {
            d.gathered = self.regroup_gathered(sim, up);
            if !d.gathered {
                d.look_at = self.look_round(sim, lead, d.look_at, REGROUP_LOOK_EVERY);
            }
            d.since = sim.time;
            r.leg_door = Some(d);
            return Some(Flow::Running);
        }
        let locked = sim.locked_doors && sim.gadgets.locked.contains(&d.door);
        // Ours: a door that does not get open is not waited at for ever (one that is locked is picked or shot open)
        if !locked && sim.time - d.since > OPEN_LIMIT + ELITE_OPEN_EXTRA {
            r.leg_door = None;
            sim.players[lead].door_met = None;
            self.go_reach = None;
            return Some(self.reached(sim, "skipped", format!("door {} did not open in {:.0} s", sim.doors[d.door].name, OPEN_LIMIT + ELITE_OPEN_EXTRA)));
        }
        // One held part open (an Elite team's crack) goes nowhere by itself: he presses it as he does a shut one
        if !door_is_shut(sim, d.door) && !door_is_held(sim, d.door) {
            // It moves: he waits for it, and steps back while he holds its leaf up
            self.back_off_leaf(sim, lead, d.door);
            return Some(Flow::Running);
        }
        if locked && !d.shot && self.shoots_locks(sim, up, r, d.door) && let Some((way, _)) = doorway_near(sim, c, sim.players[lead].player.pos) {
            r.doors = vec![d.door];
            // No go code and no walk before it: the point is where the leader stands
            if r.lock.door != Some(d.door) {
                r.way_door_point = None;
            }
            let point = *r.way_door_point.get_or_insert(sim.players[lead].player.pos);
            match self.shoot_lock(sim, up, r, way, point) {
                Shot::Going => {}
                Shot::Ended("done", _) => {
                    (d.shot, d.since) = (true, sim.time);
                    r.leg_door = Some(d);
                }
                Shot::Ended(_, why) => {
                    r.leg_door = None;
                    self.go_reach = None;
                    return Some(self.reached(sim, "skipped", why));
                }
                Shot::Nobody => (r.opener, r.lock.by_hand) = (None, true),
            }
            return Some(Flow::Running);
        }
        if sim.locked_doors && sim.gadgets.jammed.contains(&d.door) {
            r.leg_door = None;
            self.go_reach = None;
            return Some(self.reached(sim, "skipped", format!("door {} is jammed", sim.doors[d.door].name)));
        }
        // An Elite man's own moves may have taken him out of reach of the door while his men gathered: he walks on, and runs into it again
        if self.ai != RainbowAi::Original {
            let eye = sim.eye(lead);
            let to = sub(c, eye);
            let away = length(to).max(1.0);
            if sim.door_looked_at(eye, to.map(|v| v / away)) != Some(d.door) {
                r.leg_door = None;
                sim.players[lead].door_met = None;
                return None;
            }
        }
        self.press_door(sim, lead, d.door);
        Some(Flow::Running)
    }

    /// Whether the man `slot` has a terrorist to fight
    fn has_threat(&self, slot: usize) -> bool {
        self.members.iter().any(|m| m.slot == slot && m.target.is_some())
    }

    /// The man `slot` turns to a door and works it with the use key
    fn press_door(&mut self, sim: &Sim, slot: usize, door: usize) {
        // A lock is not worked through a fight
        if sim.locked_doors && sim.gadgets.locked.contains(&door) && self.has_threat(slot) {
            return;
        }
        let to = sub(sim.doors[door].center(0.0), sim.eye(slot));
        let ahead = !sim.players[slot].use_holding && !key_reaches(sim, slot, door);
        let use_key = !ahead && (sim.players[slot].use_holding || !sim.players[slot].was_use);
        self.scripts.push(Script { slot, yaw: yaw_of(to), pitch: crate::net::bot::pitch_of(to), grenade: false, fire: false, gun: false, use_key, back: false, ahead, as_he_is: false, lean: 0, keep_pace: false, reload: false });
    }

    /// A man who holds up the leaf of a door on its way turns to the door's middle and walks backward off it
    fn back_off_leaf(&mut self, sim: &Sim, slot: usize, door: usize) {
        if sim.holds_leaf(door, slot) {
            let to = sub(sim.doors[door].center(sim.door_states[door].open), sim.eye(slot));
            self.scripts.push(Script { slot, yaw: yaw_of(to), pitch: 0.0, grenade: false, fire: false, gun: false, use_key: false, back: true, ahead: false, as_he_is: false, lean: 0, keep_pace: true, reload: false });
        }
    }

    /// The men behind the leader who hold up a leaf they walked into walk back off it
    fn back_off_followers(&mut self, sim: &Sim, up: &[usize]) {
        if !sim.double_doors {
            return;
        }
        for &slot in up {
            if sim.players[slot].ai_played && self.members.iter().any(|m| m.slot == slot && m.target.is_none()) && let Some(door) = sim.players[slot].door_met {
                self.back_off_leaf(sim, slot, door);
            }
        }
    }

    /// The men behind the leader whose own walk ran into a shut door between them and the man in front open it themselves,
    /// and nobody gathers for it
    fn followers_open_doors(&mut self, sim: &Sim, up: &[usize]) {
        for w in up.windows(2) {
            let (front, slot) = (w[0], w[1]);
            if !sim.players[slot].ai_played || !self.members.iter().any(|m| m.slot == slot && m.on_follow && m.target.is_none()) {
                continue;
            }
            let Some(door) = sim.players[slot].door_met.filter(|&k| door_is_shut(sim, k)) else { continue };
            let at = |s: usize| sim.players[s].player.pos;
            let one_room = match sim.sht.as_ref() {
                Some(sht) => sht.area_of(at(slot)).map(|a| a.0) == sht.area_of(at(front)).map(|a| a.0),
                None => room_at(sim, at(slot)) == room_at(sim, at(front)),
            };
            if !one_room {
                self.press_door(sim, slot, door);
            }
        }
    }

    /// The leg's point is reached: when the count froze on the way the team regroups here first
    fn reached(&mut self, sim: &Sim, what: &'static str, detail: String) -> Flow {
        if self.team.cautious_walked >= 0.0 {
            return Flow::Done(what, detail);
        }
        let u = look_draw(self.seed, sim, 0, 0x7e60_0001);
        self.team.regroup = Some(Regroup { look_at: sim.time + REGROUP_LOOK_FIRST.0 + (REGROUP_LOOK_FIRST.1 - REGROUP_LOOK_FIRST.0) * u });
        Flow::Running
    }

    /// Whether the regroup is over: each man behind the leader in `chain` (the leader first), but one handed to another team or
    /// played by the player, is on the follow step, not in a fight and not on a ladder, and within `REGROUP_CLOSE` across of his spot beside
    /// the man in front of him or of that man himself; a hostage the same way, beside the man he follows or behind the one in front of it
    fn regroup_gathered(&self, sim: &Sim, chain: &[usize]) -> bool {
        self.closed_up(sim, chain, true)
    }

    /// `regroup_gathered` for the men alone, hostages left out
    fn men_gathered(&self, sim: &Sim, chain: &[usize]) -> bool {
        self.closed_up(sim, chain, false)
    }

    fn closed_up(&self, sim: &Sim, chain: &[usize], hostages: bool) -> bool {
        self.not_closed_up(sim, chain, hostages, true).is_none()
    }

    /// The first who keeps the men of `chain` from being closed up, and by what; `fights`: a man in one is not
    fn not_closed_up(&self, sim: &Sim, chain: &[usize], hostages: bool, fights: bool) -> Option<(Behind, &'static str)> {
        let level = follow::team_level(self.team.mode, self.team.speed);
        let member = |s: usize| self.members.iter().find(|m| m.slot == s);
        let gathered = |p: V3, front: usize, place: usize, hostage: bool| {
            let f = sim.players[front].player.pos;
            if flat(p, f) <= REGROUP_CLOSE {
                return true;
            }
            let fm = member(front);
            let front_side = if place == 1 { 0 } else { fm.map_or(1, |m| m.fol.side) };
            let yaw = fm.and_then(|m| m.fol.way).unwrap_or_else(|| dequantize(sim.players[front].look.0));
            let (a, _) = follow::formation_spot(sim, f, yaw, front_side, level, place, hostage, false);
            flat(p, a) <= REGROUP_CLOSE
        };
        for (i, &s) in chain.iter().enumerate().skip(1) {
            let Some(m) = member(s).filter(|_| sim.players[s].ai_played) else { continue };
            // An Elite man stands further off the man in front than `REGROUP_CLOSE`: where he stops by his own rule he is there
            let stands = self.ai != RainbowAi::Original && m.close;
            let why = if fights && self.busy(sim, s) {
                "in a fight or on a ladder"
            } else if !m.on_follow {
                "not following"
            } else if !(stands || gathered(sim.players[s].player.pos, chain[i - 1], i, false)) {
                "too far behind"
            } else {
                continue;
            };
            return Some((Behind::Man(s), why));
        }
        if !hostages {
            return None;
        }
        sim.hostages_following(u32::MAX, chain).into_iter().find(|&(n, whom)| {
            // In a file it walks behind the one in front of it, a man or another hostage
            if sim.hostage_lead(n).is_some_and(|lead| flat(sim.npcs[n].pos, lead) <= REGROUP_CLOSE) {
                return false;
            }
            let at = whom.and_then(|w| chain.iter().position(|&c| c == w)).unwrap_or(0);
            !gathered(sim.npcs[n].pos, chain[at], at + 1, true)
        }).map(|(n, _)| (Behind::Hostage(n), "too far behind"))
    }

    /// For the event log only: a leader who has stood `STANDS_TOLD` seconds on his walk to a point says what for, and again
    /// each `STANDS_AGAIN`
    fn tell_standing(&mut self, sim: &Sim, up: &[usize], r: &Running) {
        let (me, now) = (sim.players[up[0]].player.pos, sim.time);
        let Some((_, since, told)) = self.team.standing.filter(|&(at, ..)| flat(at, me) < super::STUCK_MOVED) else {
            self.team.standing = Some((me, now, f32::NEG_INFINITY));
            return;
        };
        if now - since < STANDS_TOLD || now - told < STANDS_AGAIN {
            return;
        }
        self.team.standing = Some((me, since, now));
        let behind = |b: Option<(Behind, &str)>| match b {
            Some((Behind::Man(s), why)) => format!("p{s} is {why}, at {:?} with {:?}", sim.players[s].player.pos.map(|v| v as i32), self.members.iter().find(|m| m.slot == s).map(|m| (m.on_follow, m.close, m.stuck, m.target))),
            Some((Behind::Hostage(n), why)) => format!("hostage n{n} is {why}, at {:?}", sim.npcs[n].pos.map(|v| v as i32)),
            None => "nobody".to_string(),
        };
        let lead = self.members.first();
        let why = if lead.is_some_and(|m| m.takes_refuge()) {
            "he reloads in cover".to_string()
        } else if r.entry_clear.is_some() {
            "the room he came into is being cleared".to_string()
        } else if self.team.regroup.is_some() {
            format!("the team closes up: {}", behind(self.not_closed_up(sim, up, true, true)))
        } else if let Some(d) = &r.leg_door {
            format!("door {}, gathered {}: {}", d.door, d.gathered, behind(self.not_closed_up(sim, up, true, true)))
        } else {
            format!("nothing the team waits for; order {:?}, stuck {:?}, target {:?}", self.order, lead.map(|m| m.stuck), lead.and_then(|m| m.target))
        };
        let step = r.item.step.clone();
        self.say(sim, "info", &step, format!("the leader has stood {:.0} s: {why}", now - since));
    }

    /// The regroup: the leader stands where he is until the men behind have closed up, and looks round
    /// while he waits (the motion only: neither body nor view turns)
    fn regroup_wait(&mut self, sim: &mut Sim, up: &[usize]) -> Flow {
        if self.regroup_gathered(sim, up) {
            self.team.regroup = None;
            self.team.cautious_walked = 0.0;
            self.go_reach = None;
            return Flow::Done("done", "regrouped".to_string());
        }
        self.hold_here(sim, up, None);
        let Some(Regroup { look_at }) = self.team.regroup else { return Flow::Running };
        self.team.regroup = Some(Regroup { look_at: self.look_round(sim, up[0], look_at, REGROUP_LOOK_EVERY) });
        Flow::Running
    }

    /// A leader who waits for his men looks round once `look_at` comes; when the next look is
    fn look_round(&self, sim: &mut Sim, lead: usize, look_at: f32, every: (f32, f32)) -> f32 {
        let now = sim.time;
        if now < look_at {
            return look_at;
        }
        let crouched = sim.players[lead].player.crouched;
        let playing = sim.players[lead].look_around.is_some_and(|t| look_around_seconds(crouched).is_some_and(|len| now - t < len));
        if !playing {
            sim.players[lead].look_around = Some(now);
        }
        let u = look_draw(self.seed, sim, lead, 0x7e60_0002);
        now + every.0 + (every.1 - every.0) * u
    }

    /// Whether this team goes by the original AI's rules of `Sim::fight_on_the_move`: an elite team does not
    fn fights_as_original(&self, sim: &Sim) -> bool {
        self.ai != RainbowAi::Elite && sim.original_brain && sim.fight_on_the_move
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
        // par+: rainbow_ai
        // Nor does it give up while an entry on its way stands
        if self.route_entry_runs() {
            r.best_at = now;
        }
        let feet = sim.players[up[0]].player.pos;
        let d = flat(feet, goal);
        if d <= radius && (feet[1] - goal[1]).abs() < 150.0 {
            return Leg::Arrived;
        }
        // A leg held by fire is no leg that makes no headway
        if self.held_by_fire() {
            r.best_at = now;
        }
        if d < r.best - LEG_HEADWAY {
            r.best = d;
            r.best_at = now;
        } else if now - r.best_at > LEG_PATIENCE {
            return Leg::Failed;
        }
        if self.fights_as_original(sim) {
            self.go_within = Some((goal, radius));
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
        let Some(Queued { step: Step::MoveTo { at: next, .. }, order: false, .. }) = self.team.queue.front() else { return false };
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

    /// The point of the leader's way a room clear looks ahead to: `ROUTE_AHEAD` along the way he walks from `feet`
    fn way_point_ahead(&self, leader: usize, feet: V3) -> Option<V3> {
        let Order::Go { point: goal, reached: false } = self.order else { return None };
        let m = self.members.iter().find(|m| m.slot == leader)?;
        let mut way: Vec<V3> = match (&m.way, &m.nav) {
            (Some(w), _) => w.points.iter().copied().collect(),
            (None, Some(n)) if m.pursuit.is_some() => n.way_ahead().collect(),
            _ => Vec::new(),
        };
        if way.is_empty() {
            way.push(goal);
        }
        let (mut at, mut left) = (feet, ROUTE_AHEAD);
        for p in way {
            let d = flat(at, p);
            if d >= left {
                return Some(std::array::from_fn(|i| at[i] + (p[i] - at[i]) * left / d));
            }
            (at, left) = (p, left - d);
        }
        Some(at)
    }

    fn advance_with_clear(&mut self, sim: &mut Sim, up: &[usize], codes: &[f32; 4], r: &mut Running, ai_led: bool) -> Flow {
        if ai_led && self.ai == RainbowAi::Original && self.team.search.is_none()
            && matches!(r.item.step, Step::MoveTo { .. })
        {
            self.tell_standing(sim, up, r);
            let leader = up[0];
            let feet = sim.players[leader].player.pos;
            let before = r.move_from.replace((leader, feet));
            if r.entry_clear.is_none() && matches!(self.team.mode, RoeMode::Engage | RoeMode::SilentEngage)
                && matches!(self.team.speed, RoeSpeed::Cautious | RoeSpeed::Normal)
                && let Some((room, ahead, centre)) = room_ahead(sim, before.filter(|&(was, _)| was == leader).map(|(_, from)| from), feet, self.way_point_ahead(leader, feet))
            {
                let step = Step::ClearRoom { at: centre.unwrap_or(feet) };
                if centre.is_none() {
                    sim.cleared_rooms.insert(room);
                    self.say(sim, "done", &step, format!("room {room} has nowhere to clear it from: cleared"));
                } else {
                    self.say(sim, "info", &step, format!("clearing room {room}"));
                    let mut clear = Running::new(Queued { step, order: true, search: false }, sim.time);
                    clear.clear_entry = Some((room, ahead));
                    r.entry_clear = Some(Box::new(clear));
                }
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

    /// The man whose wait it is may answer the go code, when the radio is quiet. One a person plays says nothing
    fn answer_go(&mut self, sim: &Sim, up: &[usize]) {
        let (chance, third) = radio_draws(sim.time, up[0]);
        if let Some(kind) = go_answer(self.team.mode, self.team.speed, chance, third).filter(|_| sim.players[up[0]].ai_played) {
            self.said.push(super::Said { line: Line::Kind(kind), speaker: up[0], roll: up[0] as u32, then: None, due: 0.0, idle: true });
        }
    }

    /// A wait for a go code runs on in a hold, in the original AI's team: the code ends it then and
    /// there, and the team walks when the hold ends
    fn held_wait(&mut self, sim: &mut Sim, up: &[usize], codes: &[f32; 4]) {
        let Some(r) = self.team.cur.as_ref() else { return };
        let step = r.item.step.clone();
        // The stock stack at its doorway hears a code too: its wait ends, and it goes on when the hold does
        if let Step::GrenadeRoom { n: code, .. } = step
            && r.stage == Stage::Stack
            && !r.cleared
        {
            let since = r.arrived.unwrap_or(sim.time);
            if r.doorway.is_some()
                && (r.arrived.is_some() || Self::at_spots(sim, &r.spots))
                && (0..4).contains(&code)
                && self.team.may_go(codes, code, sim.time, since, self.team.set_out.unwrap_or(since), sim.plan_execution)
                && let Some(r) = self.team.cur.as_mut()
            {
                r.cleared = true;
            }
            return;
        }
        let Step::WaitFor { code } = step else { return };
        let since = r.arrived.unwrap_or(sim.time);
        if !(0..4).contains(&code) || !self.team.may_go(codes, code, sim.time, since, self.team.set_out.unwrap_or(since), sim.plan_execution) {
            return;
        }
        self.team.cur = None;
        self.team.finished += 1;
        (self.team.set_out, self.team.held_from) = (None, None);
        self.answer_go(sim, up);
        self.say(sim, "done", &step, code_name(code));
    }

    /// A breach's steps go on in a hold, as the original has them: a go code sets the charge off, and the way back
    /// from it is walked. The walks to the door and to the charge stop, and a charge with no code waits for the end of
    /// the hold
    fn held_breach(&mut self, sim: &mut Sim, up: &[usize], codes: &[f32; 4]) {
        let Some(mut r) = self.team.cur.take() else { return };
        let Step::BreachDoor { at, n } = r.item.step else {
            self.team.cur = Some(r);
            return;
        };
        // A team with no charge and no shut door, or one not yet looked at, goes on when the hold is over
        if r.thrower.is_none() && (r.plain || !r.door_looked) {
            self.team.cur = Some(r);
            return;
        }
        let had = self.spots.len();
        // A walk that is held is none that makes no headway
        r.best_at = sim.time;
        let order = self.order;
        let flow = self.breach(sim, up, codes, &mut r, at, n);
        self.order = order;
        // Nobody walks but back from the charge: only a man already on his spot keeps it
        let back = r.thrower.is_some() && matches!(r.stage, Stage::Back | Stage::Detonate);
        let mut new = self.spots.split_off(had);
        if !back {
            new.retain(|s| flat(sim.players[s.slot].player.pos, s.at) <= SNIPE_PLACED);
            // Near enough to keep his spot, and still short of it: where he is is his spot
            new.iter_mut().for_each(|s| s.at = sim.players[s.slot].player.pos);
        }
        self.spots.extend(new);
        match flow {
            Flow::Done(what, detail) => self.finish_step(sim, up, r, what, detail),
            Flow::Running => self.team.cur = Some(r),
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
            Step::Other(ref line) => match Extra::of(&step) {
                Some(Extra::Throw { grenade, at, spot }) => self.throw_spot(sim, up, r, grenade, at, spot),
                Some(order @ (Extra::Way { .. } | Extra::Clear { .. })) => self.take_door(sim, up, r, order),
                Some(Extra::Search { code }) => {
                    let set_out = self.team.set_out.unwrap_or(sim.time);
                    // A go code already given lets it on at once, as it does a plain wait
                    if (0..4).contains(&code) && self.team.search_may_go(codes, code, sim.time, sim.time, set_out, sim.plan_execution) {
                        return Flow::Done("done", format!("no search: {} was given", code_name(code)));
                    }
                    let said = self.begin_search(sim, false);
                    match self.team.search.as_mut() {
                        Some(run) => {
                            (run.until, run.set_out) = (Some(code), set_out);
                            Flow::Done("done", "searches from here".to_string())
                        }
                        // With no search the point's wait stands as it is
                        None if code != -1 => {
                            self.say(sim, "info", &step, said);
                            r.becomes(Step::WaitFor { code });
                            Flow::Running
                        }
                        None => Flow::Done("skipped", said.to_string()),
                    }
                }
                None => Flow::Done("skipped", format!("not understood: {line}")),
            },
            Step::MoveTo { at, .. } => {
                let Some(goal) = r.goal.or_else(|| floor_of(sim, at)) else { return Flow::Done("skipped", "no floor at the point".to_string()) };
                r.goal = Some(goal);
                if sim.plan_execution && !r.item.order {
                    return self.plan_leg(sim, up, r, at, true);
                }
                self.team.regroup = None;
                self.go_reach = None;
                match if !r.item.order && self.passed_move_point(sim, up[0], goal) { Leg::Arrived } else { self.go_to(sim, up, r, goal, LEG_ARRIVE) } {
                    Leg::Moving => Flow::Running,
                    Leg::Arrived => Flow::Done("done", String::new()),
                    Leg::Failed => Flow::Done("skipped", "no headway toward the point".to_string()),
                }
            }
            Step::WaitFor { code } => {
                let held = crate::plan::holds::Hold::of(code).is_some();
                if !held && !(0..4).contains(&code) {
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
                if self.team.may_go(codes, code, now, since, self.team.set_out.unwrap_or(since), sim.plan_execution) {
                    if !held {
                        self.answer_go(sim, up);
                    }
                    Flow::Done("done", if held { "its wait is over".to_string() } else { code_name(code).to_string() })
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
    fn post(&mut self, sim: &mut Sim, up: &[usize], codes: &[f32; 4], r: &mut Running, at: V3, watch: Option<V3>, code: i32) -> Flow {
        let now = sim.time;
        let planned = sim.plan_execution && !r.item.order;
        if r.stage == Stage::Go && planned {
            if r.node.is_none() && floor_of(sim, at).is_none() {
                return Flow::Done("skipped", "no floor at the post".to_string());
            }
            // The walk to the post is a leg of the plan; however it ends, he is at his post
            match self.plan_leg(sim, up, r, at, false) {
                Flow::Running => return Flow::Running,
                Flow::Done(..) => {
                    r.stage = Stage::Post;
                    r.arrived = Some(now);
                }
            }
        }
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
        // A plan's post holds no time of its own: its go code comes (at once when it names none, else when the code is
        // in its window) and the step ends the tick after
        let ended = r.came.is_some_and(|t| now > t) && !r.item.order;
        self.post_runs(sim, up, codes, r, at, watch, code);
        let held = now - r.arrived.unwrap_or(now);
        let since = r.arrived.unwrap_or(now);
        if r.item.order {
            let released = codes.iter().any(|&c| c >= since) || held >= ORDER_POST;
            return if released { Flow::Done("done", format!("held {held:.0} s")) } else { Flow::Running };
        }
        if ended {
            let over = match r.item.step {
                // A Snipe is over once its copies are dropped
                Step::Snipe { .. } => r.snipe.is_none(),
                _ => self.post_over(sim, up),
            };
            if !planned || !r.handed || over {
                return Flow::Done("done", format!("held {held:.0} s"));
            }
        }
        Flow::Running
    }

    /// What runs at a post once the team is there, held or not: the go code of a plan's post is noted, a plan's post
    /// gives its spots, and on his spot a man looks about
    #[allow(clippy::too_many_arguments)]
    fn post_runs(&mut self, sim: &mut Sim, up: &[usize], codes: &[f32; 4], r: &mut Running, at: V3, watch: Option<V3>, code: i32) {
        self.note_code(sim, codes, r, code);
        // An order's post is only held, but a "snipe here" (`snipe_anywhere`) covers what he sees as a plan's Snipe does
        let snipe_here = r.item.order && self.snipe_anywhere && matches!(r.item.step, Step::Snipe { at, target, .. } if flat(at, target) <= SNIPE_NO_AIM);
        if !r.item.order || snipe_here {
            self.man_post(sim, up, r, at, watch);
        } else {
            self.keep_spots(sim, r);
            if !matches!(r.item.step, Step::Snipe { .. }) {
                self.look_about(sim, up, r);
            }
        }
    }

    /// A team held in place walks nowhere, and the post it has come to runs on
    fn held_post(&mut self, sim: &mut Sim, up: &[usize], codes: &[f32; 4]) {
        let Some(mut r) = self.team.cur.take() else { return };
        let post = match r.item.step {
            Step::Cover { at, watch, code } => Some((at, Some(watch), code)),
            Step::Defend { at, code } => Some((at, None, code)),
            Step::Snipe { at, target, code } => Some((at, Some(target), code)),
            _ => None,
        };
        if let Some((at, watch, code)) = post.filter(|_| r.stage == Stage::Post) {
            self.post_runs(sim, up, codes, &mut r, at, watch, code);
        }
        self.team.cur = Some(r);
    }

    /// Keeps that the go code of the plan's post under way has come
    fn note_code(&mut self, sim: &Sim, codes: &[f32; 4], r: &mut Running, code: i32) {
        let now = sim.time;
        let since = r.arrived.unwrap_or(now);
        if !r.item.order && r.came.is_none() && self.team.may_go(codes, code, now, since, self.team.set_out.unwrap_or(since), sim.plan_execution) {
            r.came = Some(now);
        }
    }

    /// The team the player leads, at a Cover, Defend or Snipe post he has reached: the men behind him take its spots,
    /// as a team the AI leads does, and hold them till the plan walks on with the code
    fn man_players_post(&mut self, sim: &mut Sim, human: usize, up: &[usize]) {
        if !self.team.follow {
            self.team.at_post = None;
            return;
        }
        // Another order of the player's has the men: their places on the post wait under it
        if !matches!(self.order, Order::Follow | Order::Hold) || self.team.cur.is_some() || self.team.search.is_some() || self.team.search_hold
            || self.team.queue.iter().any(|q| q.order)
        {
            return;
        }
        let reached = self.team.set_out.is_some() || self.team.post_came.is_some();
        let post = self.team.queue.front().filter(|_| reached).and_then(|q| match q.step {
            Step::Cover { at, watch, .. } => Some((q.step.clone(), at, Some(watch))),
            Step::Defend { at, .. } => Some((q.step.clone(), at, None)),
            Step::Snipe { at, target, .. } => Some((q.step.clone(), at, Some(target))),
            _ => None,
        });
        let Some((step, at, watch)) = post else {
            self.team.at_post = None;
            return;
        };
        let mut r = self.team.at_post.take().filter(|r| r.item.step == step)
            .unwrap_or_else(|| Box::new(Running::new(Queued { step: step.clone(), order: false, search: false }, sim.time)));
        let chain: Vec<usize> = std::iter::once(human).chain(up.iter().copied()).collect();
        // The player's cursor keeps the code of his post
        r.came = self.team.post_came;
        self.man_post(sim, &chain, &mut r, at, watch);
        self.team.at_post = Some(r);
    }

    /// The men of `up`, its head first, at a plan's post: given their spots, and on them each looks about
    fn man_post(&mut self, sim: &mut Sim, up: &[usize], r: &mut Running, at: V3, watch: Option<V3>) {
        match (&r.item.step, watch) {
            (Step::Snipe { .. }, Some(aim)) => {
                // Its code come, nothing is handed out, and what was is dropped
                if r.came.is_some() {
                    self.drop_snipe(sim, up, r);
                } else if !r.handed {
                    self.hand_out_snipe(sim, up, r, at, aim);
                }
                self.step_snipe(sim, up, r);
            }
            _ => {
                if !r.handed {
                    self.hand_out_post(sim, up, r, at, watch);
                }
                if r.handed {
                    self.look_about(sim, up, r);
                }
                self.keep_spots(sim, r);
            }
        }
    }

    /// The men at a Cover or Defend post: each on his spot looks around, and the one man of a Defend turns about.
    /// Their timers run only while a man stands on his spot and is not in a fight
    fn look_about(&mut self, sim: &mut Sim, up: &[usize], r: &mut Running) {
        let now = sim.time;
        let dt = super::super::TICK;
        // The head of a team the player leads is none of its men
        let men: Vec<usize> = up.iter().copied().filter(|&s| self.mine(s)).collect();
        let lone = matches!(r.item.step, Step::Defend { .. }) && men.len() == 1;
        for slot in men {
            let spot = r.spots.iter().position(|s| s.slot == slot);
            let look = dequantize(sim.players[slot].look.0);
            let way = spot.map_or(look, |i| yaw_of(sub(r.spots[i].face, r.spots[i].at)));
            // The head of the team stands on the post itself; a man with no spot stays where he is, and looks nowhere
            let stands = match (spot, &r.item.step) {
                (Some(i), _) => Some(r.spots[i].at),
                (None, &(Step::Cover { at, .. } | Step::Defend { at, .. })) if slot == up[0] => Some(at),
                _ => None,
            };
            // The head of an order's post has come to it once its walk there is over
            let near = if spot.is_none() && r.item.order { LEG_ARRIVE } else { SNIPE_PLACED };
            let there = stands.is_some_and(|at| flat(sim.players[slot].player.pos, at) <= near);
            let draw = |seed: u64, sim: &Sim, range: (f32, f32), k: u64| range.0 + (range.1 - range.0) * look_draw(seed, sim, slot, k);
            if !there || self.busy(sim, slot) {
                continue;
            }
            if lone && r.turn.is_none() {
                r.turn = Some((draw(self.seed, sim, LONE_TURN_FIRST, 0x10e_7a11), false, way));
            }
            let i = match r.looks.iter().position(|l| l.0 == slot) {
                Some(i) => i,
                None => {
                    r.looks.push((slot, draw(self.seed, sim, POST_LOOK_FIRST, 0x10e_7a13)));
                    r.looks.len() - 1
                }
            };
            if let Some(turn) = r.turn.as_mut().filter(|_| lone) {
                turn.0 -= dt;
                if turn.0 <= 0.0 {
                    *turn = (draw(self.seed, sim, LONE_TURN_EVERY, 0x10e_7a12), !turn.1, turn.2);
                    match spot {
                        // The point he looked at, mirrored through where he stands
                        Some(i) => {
                            let s = &mut r.spots[i];
                            s.face = [2.0 * s.at[0] - s.face[0], s.face[1], 2.0 * s.at[2] - s.face[2]];
                        }
                        None => self.front = if turn.1 { (turn.2 + 180.0).rem_euclid(360.0) } else { turn.2 },
                    }
                }
            }
            // His look timer waits till he has come round to the way he is to look: till one tick's turn
            // would finish it
            if spot.is_some() && angle_between(look, way).abs() > crate::sim::original_ai::TURN_CAP * dt {
                continue;
            }
            r.looks[i].1 -= dt;
            if r.looks[i].1 <= 0.0 {
                let crouched = sim.players[slot].player.crouched;
                if !sim.players[slot].look_around.is_some_and(|t| look_around_seconds(crouched).is_some_and(|len| now - t < len)) {
                    sim.players[slot].look_around = Some(now);
                    r.looks[i].1 = draw(self.seed, sim, POST_LOOK_EVERY, 0x7e60_0002);
                }
            }
        }
    }

    /// A post's spots, once: when the team has gathered (each member within 120, x and z, of the
    /// one ahead of it or of its own follow spot behind that one), each is given its spot about the post (`post_spot`; d toward the watched point, for a Defend the
    /// way the leader looks), snapped to the floor and taken only when the way from the post to it
    /// is clear for a body; a member whose spot is not stays where he is
    fn hand_out_post(&mut self, sim: &Sim, up: &[usize], r: &mut Running, post: V3, watch: Option<V3>) {
        if !self.post_gathered(sim, up) {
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
        // A head the player plays is left out of the count of the men
        let led = usize::from(!self.mine(up[0]));
        // The point a man at `at` faces to look the way `dir`
        let toward = |at: V3, dir: [f32; 2]| [at[0] + 200.0 * dir[0], at[1] + eye, at[2] + 200.0 * dir[1]];
        r.spots = up.iter().enumerate().skip(1).filter_map(|(k, &slot)| {
            let (xz, dir) = post_spot(base, d, k - led, m - led, watch.is_none(), false);
            let at = spot_floor(sim, [xz[0], base[1], xz[1]])?;
            let clear = post_way_clear(sim, base, at, radius);
            clear.then_some(Spot { slot, at, face: toward(at, dir), pitch: false })
        }).collect();
        // A man with none keeps his step on the post all the same, so he goes after nobody: behind a head the player plays
        // he is held where he stands, facing as he does (an AI head stands at the post, and his men with him)
        if led == 1 {
            r.stays = up.iter().skip(1).filter(|&&slot| self.mine(slot) && !r.spots.iter().any(|s| s.slot == slot)).map(|&slot| {
                let at = sim.players[slot].player.pos;
                let yaw = dequantize(sim.players[slot].look.0).to_radians();
                Spot { slot, at, face: toward(at, [-yaw.sin(), yaw.cos()]), pitch: false }
            }).collect();
        }
    }

    /// Whether the men behind the leader have gathered for a post's spots: with the original's plan rules as for a
    /// regroup (`men_gathered`), hostages left out
    fn post_gathered(&self, sim: &Sim, up: &[usize]) -> bool {
        if sim.plan_execution { self.men_gathered(sim, up) } else { Self::gathered(sim, up) }
    }

    /// Whether a Snipe can be handed out: with the original's plan rules every man behind the leader holds a copy of a
    /// post already, at any range, or each is on the follow step and near (`closed_up`); a fight holds nobody back, a
    /// ladder does
    fn snipe_gathered(&self, sim: &Sim, up: &[usize]) -> bool {
        if !sim.plan_execution {
            return Self::gathered(sim, up);
        }
        let mut men = up.iter().skip(1).copied().filter(|&s| sim.players[s].ai_played && self.mine(s)).peekable();
        if men.clone().any(|s| sim.players[s].ladder.is_some()) {
            return false;
        }
        let on_post = |s: usize| self.team.at_post.as_ref().is_some_and(|r| {
            r.spots.iter().chain(&r.stays).any(|p| p.slot == s) || r.snipe.as_ref().is_some_and(|n| n.entries.iter().any(|e| e.slot == s))
        });
        (men.peek().is_some() && men.all(on_post)) || self.not_closed_up(sim, up, false, false).is_none()
    }

    /// The code of a Snipe handed out has come: every man drops his copy, once none of them is on a ladder
    fn drop_snipe(&self, sim: &Sim, up: &[usize], r: &mut Running) {
        if r.handed && !up.iter().skip(1).any(|&s| self.mine(s) && sim.players[s].ladder.is_some()) {
            r.snipe = None;
            r.spots.clear();
        }
    }

    /// Whether a post with its spots given is over once its go code has come: no man behind the leader is in a fight or
    /// on a ladder
    fn post_over(&self, sim: &Sim, up: &[usize]) -> bool {
        up.iter().skip(1).all(|&s| !self.busy(sim, s))
    }

    /// Whether the man `slot` is one of the team's the AI plays (the man the player plays is none of them)
    pub(super) fn mine(&self, slot: usize) -> bool {
        self.members.iter().any(|m| m.slot == slot)
    }

    /// Whether the man `slot` of the team is off its step: in a fight, or on a ladder (the player's man never is)
    fn busy(&self, sim: &Sim, slot: usize) -> bool {
        // (a man who walks on past an enemy is still on his step)
        let walks_on = self.walks_on(sim);
        sim.players[slot].ai_played && (sim.players[slot].ladder.is_some() || self.members.iter().any(|m| m.slot == slot && m.may_fight && m.target.is_some() && (!walks_on || m.fighting)))
    }

    /// Whether a man has left the team's step for now: on a ladder, or stopped to fight
    fn away_from_the_step(&self, sim: &Sim, slot: usize) -> bool {
        sim.players[slot].ladder.is_some() || self.members.iter().any(|m| m.slot == slot && m.fighting && m.target.is_some())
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
        if !self.snipe_gathered(sim, up) {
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
            let range = sim.world.look_hit(from, [d[0], 0.0, d[1]], sim.sight).map_or(sim.sight, |h| h.dist.min(sim.sight));
            [from[0] + d[0] * range, from[1], from[2] + d[1] * range]
        } else {
            aim
        };
        let hands: Vec<SnipeHand> = up.iter().filter(|&&slot| self.mine(slot)).map(|&slot| self.snipe_hand(sim, slot)).collect();
        let mut listed = snipe_list(&hands);
        // The man the player plays is listed last, never shoots and counts for nothing in who does
        if !self.mine(up[0]) {
            listed.push((up[0], false));
        }
        let entries = listed.into_iter().enumerate().filter_map(|(k, (slot, shooter))| {
            let index = up.iter().position(|&s| s == slot)?;
            // The player has a place in the list and is moved nowhere
            let leader_at_post = !self.mine(slot) || (k == 0 && index == 0);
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
            if !alive(sim, e.slot) || !e.assigned || !e.placed || !self.members.iter().any(|m| m.slot == e.slot) {
                continue;
            }
            let slot = e.slot;
            let member_idx = self.members.iter().position(|m| m.slot == slot);
            let has_target = member_idx.is_some_and(|i| self.members[i].target.is_some());
            // A shooter whose target is gained, changed or lost calls it on that tick, while his team's
            // snipers are held from firing
            if e.shooter {
                let target = member_idx.and_then(|i| self.members[i].target());
                if target != e.last_target && self.snipers_hold() {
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
        self.spots.extend(r.spots.iter().chain(&r.stays).filter(|s| alive(sim, s.slot)).copied());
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
    fn released(codes: &[f32; 4], code: i32, now: f32, since: f32, set_out: f32, original: bool, early: bool) -> bool {
        if original {
            code_in(codes, code, now, set_out, early)
        } else {
            !(0..4).contains(&code) || codes[code as usize] >= since
        }
    }

    /// Throw a grenade into a room, as the original's GrenadeRoom does: the doorway within 350 of the point; the best at grenades
    /// of those who carry one throws and the one after him opens; the team stacks on both sides of the
    /// doorway, the opener and the thrower nearest it; once all are there and the go code allows,
    /// the opener opens the door; the thrower aims level at the doorway at eye height (leaning toward
    /// it where, upright, the grenade would strike the opening), holds the throw to nine tenths of
    /// its power and lets go; the team holds the stack until the bang.
    #[allow(clippy::too_many_arguments)]
    fn throw_room(&mut self, sim: &mut Sim, up: &[usize], codes: &[f32; 4], r: &mut Running, kind: Grenade, at: V3, code: i32) -> Flow {
        let now = sim.time;
        let label = if kind == Grenade::Flashbang { "flashbang" } else { "frag grenade" };
        let step = Step::GrenadeRoom { grenade: kind, n: code, at };
        // The original's order of things, for the stock team: an elite team's is its own
        let stock = self.ai != RainbowAi::Elite;
        if r.doorway.is_none() {
            let leader = sim.players[up[0]].player.pos;
            let Some((d, doors)) = doorway_near(sim, at, leader) else {
                self.cant(now, up[0]);
                return Flow::Done("skipped", format!("no doorway within {:.0} of the point to throw a {label} through", room::DOORWAY_NEAR));
            };
            // The stock team gathers behind its leader before anything
            // (only where the men follow as the original's do, which is what brings them in; and not on the step's first
            // tick, when they are not yet told apart from the player's own)
            if stock && sim.original_brain && (r.began >= now || !self.men_gathered(sim, up)) {
                self.hold_here(sim, up, None);
                return Flow::Running;
            }
            let carriers = Need::Grenade(kind).carriers(sim, up);
            let Some(thrower) = ablest(sim, carriers, |p| p.grenades_skill) else {
                self.cant(now, up[0]);
                return Flow::Done("skipped", format!("no one carries a {label}"));
            };
            r.thrower = Some(thrower);
            r.doorway = Some(d);
            r.doors = doors;
            // An automatic door that stands shut refuses the order
            if stock && sim.auto_doors && r.doors.iter().any(|&i| sim.doors[i].auto && sim.door_states[i].open < 0.9) {
                self.cant(now, up[0]);
                return Flow::Done("skipped", format!("the door of that doorway is automatic: no {label} thrown"));
            }
            self.lay_stack(sim, up, r, &step);
        }
        let Some(d) = r.doorway else { return Flow::Running };
        let Some(mut thrower) = r.thrower else { return Flow::Done("skipped", "no thrower".to_string()) };
        // Until the grenade is thrown, a thrower down hands the order to another who carries one, and an opener down
        // hands the door to another, each with the team given new places
        if stock && r.released.is_none() {
            let down = !alive(sim, thrower);
            if down {
                let carriers = Need::Grenade(kind).carriers(sim, up);
                let Some(next) = ablest(sim, carriers, |p| p.grenades_skill) else {
                    self.cant(now, up[0]);
                    return Flow::Done("skipped", format!("the thrower is down, and no one else carries a {label}"));
                };
                thrower = next;
                r.thrower = Some(next);
            }
            if down || r.opener.is_some_and(|o| !alive(sim, o) && r.doors.iter().any(|&i| sim.door_states[i].open < 0.9)) {
                self.lay_stack(sim, up, r, &step);
                return Flow::Running;
            }
        }
        // With no door there is no opener
        let opener = r.opener.unwrap_or(thrower);
        // Par+: the rainbow_ai setting. The player has taken the thrower over: his throw is put away (`Sim::make_own`)
        // and another takes the order
        if r.released.is_none() && (self.throw_checked(sim, r) || sim.men_go_on) && !up.contains(&thrower) && alive(sim, thrower) && !sim.players[thrower].throw.is_some_and(|t| t.thrown) {
            (r.doorway, r.thrower, r.aim, r.search, r.back_by) = (None, None, None, None, None);
            (r.placed, r.swung, r.looked_again, r.swapped) = (false, false, false, None);
            r.stage = Stage::Go;
            return Flow::Running;
        }
        // (an elite team's grenade already away goes on without him)
        if (r.released.is_none() || !self.throw_checked(sim, r)) && !alive(sim, thrower) {
            // Down in a fight at the doorway: the step starts over with another who carries one
            if r.fought {
                r.start_over_after_fight(now);
                return Flow::Running;
            }
            return Flow::Done("skipped", "the thrower is down".to_string());
        }
        let opener = if alive(sim, opener) { opener } else { thrower };
        if r.released.is_some() && r.flight.is_none() {
            r.flight = sim.thrown.iter().filter(|t| t.owner == thrower).map(|t| t.flying.id).max().filter(|&id| id > 0);
        }
        if r.released.is_some()
            && let Some(g) = sim.thrown.iter().find(|t| Some(t.flying.id) == r.flight)
        {
            let was = r.burst.unwrap_or_else(|| sim.eye(thrower));
            r.through |= crosses(&d, was, g.grenade.pos);
            r.burst = Some(g.grenade.pos);
        }
        // Par+: the rainbow_ai setting. While the grenade has not left his hand, the doorway is watched and fought for
        if matches!(r.stage, Stage::Open | Stage::Opening | Stage::Equip | Stage::Charge | Stage::Swing)
            && r.released.is_none() && !sim.players[thrower].throw.is_some_and(|t| t.thrown)
        {
            self.door_cover(sim, up, r, &d, thrower, Some(opener));
            if matches!(r.stage, Stage::Equip | Stage::Charge | Stage::Swing) && self.door_fight(sim, r, thrower) {
                self.keep_spots(sim, r);
                return Flow::Running;
            }
        }
        match r.stage {
            Stage::Stack => {
                self.keep_spots(sim, r);
                let there = Self::at_spots(sim, &r.spots);
                if there || now - r.began > STACK_LIMIT {
                    if !there && r.arrived.is_none() {
                        self.say(sim, "info", &step, format!("not every member came to its spot in {STACK_LIMIT:.0} s"));
                    }
                    let since = *r.arrived.get_or_insert(now);
                    if r.cleared || Self::released(codes, code, now, self.team.code_since(since), self.team.set_out.unwrap_or(since), sim.plan_execution, self.team.early_codes) {
                        r.cleared = true;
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
                            let checked = self.throw_checked(sim, r);
                            if let Some(at) = aim.filter(|&at| !checked || throw_goes_in(sim, &d, thrower, sim.eye(thrower), at, kind, room::THROW_POWER)) {
                                r.aim = Some(Aim { yaw: yaw_of(sub(at, sim.eye(thrower))), pitch: 0.0, at, lean: 0, power: room::THROW_POWER });
                            }
                            self.keep_spots(sim, r);
                            return Flow::Running;
                        }
                        super::elite::DoorWay::Skip(why) => return Flow::Done("skipped", why.to_string()),
                    }
                }
                // His time counts from the end of his work on the lock, not while he picks it
                if self.ai == RainbowAi::Elite && sim.is_picking(opener) {
                    r.until = now + OPEN_LIMIT;
                }
                let open = r.doors.iter().all(|&i| sim.door_states[i].open >= 0.9);
                let moving = r.doors.iter().any(|&i| sim.door_states[i].opening);
                // Ours: a door that stays shut (an automatic one whose plate no one stands on) gives the step up
                if !open && !moving && !r.doors.is_empty() && now > r.until + OPEN_LIMIT {
                    return Flow::Done("skipped", format!("the door stayed shut: not opened for the {label} in {:.0} s", 2.0 * OPEN_LIMIT));
                }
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
                            sim.team_open(i, opener);
                        }
                    }
                    self.keep_spots(sim, r);
                    // His own leaf held by him, the opener walks back off it
                    if sim.double_doors {
                        for &i in &r.doors {
                            self.back_off_leaf(sim, opener, i);
                        }
                    }
                    return Flow::Running;
                }
                if now > r.until && r.doors.iter().any(|&i| !(sim.auto_doors && sim.doors[i].auto)) {
                    for &i in &r.doors {
                        if !(sim.auto_doors && sim.doors[i].auto) {
                            sim.team_open(i, opener);
                        }
                    }
                    if !std::mem::replace(&mut r.forced, true) {
                        self.say(sim, "info", &step, format!("door opened for the opener, slot {opener}: it did not open it in {OPEN_LIMIT:.0} s"));
                    }
                    r.stage = Stage::Opening;
                    self.keep_spots(sim, r);
                    return Flow::Running;
                }
                // The opener faces the door from its spot and presses use; out of reach of it, it
                // goes to the door's middle on the team's side first
                let door = r.doors[0];
                let c = sim.doors[door].center(0.0);
                let eye = sim.eye(opener);
                // He leaves his spot and walks straight at the door till his use key works it; where a step or a wall is in
                // his way, he goes round to its front, below
                if sim.charge_rules && walks_to_door(sim, opener, door) {
                    self.spots.extend(r.spots.iter().filter(|s| s.slot != opener && alive(sim, s.slot)).copied());
                    self.press_door(sim, opener, door);
                    return Flow::Running;
                }
                let reach = !sim.charge_rules && dist3(eye, c) <= 200.0;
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
                    let mut script = Script { slot: opener, yaw: yaw_of(to), pitch: crate::net::bot::pitch_of(to), grenade: false, fire: false, gun: false, use_key: false, back: false, ahead: false, as_he_is: false, lean: 0, keep_pace: false, reload: false };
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
                // Par+: the rainbow_ai setting. Once it has left his hand the order goes on by the grenade: a man down,
                // taken over or slow to put his other away holds no one up
                if let Some(t) = r.released.filter(|_| matches!(r.stage, Stage::Swing | Stage::Stow) && self.throw_checked(sim, r))
                    && (!alive(sim, thrower) || !up.contains(&thrower) || now > t + SWING_LIMIT)
                {
                    r.stage = Stage::After;
                    r.until = t + if kind == Grenade::Flashbang { room::AFTER_FLASH } else { room::AFTER_FRAG };
                    r.winding = None;
                    return Flow::Running;
                }
                // It lets go from its eye, where its aim at the doorway starts
                sim.players[thrower].throw_from_eye = true;
                let p = &sim.players[thrower];
                // Off its spot, it goes back to it first
                let home = r.spots.iter().find(|s| s.slot == thrower).map(|s| s.at);
                // (on his way to a place the search sent him to, that walk has its own limit below)
                if r.stage == Stage::Equip && !(r.placed && r.aim.is_none()) && home.is_some_and(|h| flat(p.player.pos, h) > room::BACK_TO_SPOT) {
                    // Ours: cut off from it, he does not hold the team for ever
                    if now > *r.back_by.get_or_insert(now + STACK_LIMIT) {
                        return Flow::Done("skipped", format!("slot {thrower} could not get back to its spot to throw the {label}"));
                    }
                    r.until = r.until.max(now + 1.0);
                    return Flow::Running;
                }
                let checked = self.throw_checked(sim, r);
                // A frag's throw is looked for with it in his hand: the team is at its spots by then
                let ready = kind != Grenade::FragGrenade || (sim.players[thrower].equipped_grenade && holding_kind(&sim.players[thrower], kind));
                // Par+: the rainbow_ai setting. It was kept in his hand as it was about to leave it: on to the next throw
                if let Some(why) = sim.players[thrower].throw_refused.take() {
                    r.kept = Some(why);
                    (r.aim, r.swung, r.placed) = (None, false, false);
                    if let Some(s) = r.search.as_mut() {
                        s.leave_place();
                    }
                    r.stage = Stage::Equip;
                    r.until = now + EQUIP_LIMIT;
                }
                if r.stage == Stage::Equip && r.aim.is_none() && checked && ready {
                    let feet = sim.players[thrower].player.pos;
                    // Sent to another place, he is there before the throw is looked at from where he stands
                    let off = r.spots.iter().find(|s| s.slot == thrower).is_some_and(|s| flat(feet, s.at) > SPOT_ARRIVE + 8.0);
                    if r.placed && off && now <= r.back_by.unwrap_or(now) {
                        r.until = r.until.max(now + 1.0);
                        return Flow::Running;
                    }
                    // He could not get there: that place is left out
                    if r.placed && off {
                        r.placed = false;
                        r.back_by = None;
                        // He searches on from where he stands, and the man who took his spot has his own again
                        if let Some(s) = r.spots.iter_mut().find(|s| s.slot == thrower) {
                            s.at = feet;
                        }
                        if let Some((other, at)) = r.swapped.take()
                            && let Some(s) = r.spots.iter_mut().find(|s| s.slot == other)
                        {
                            s.at = at;
                        }
                        if let Some(s) = r.search.as_mut() {
                            s.give_up_place();
                        }
                    }
                    let search = r.search.get_or_insert_with(|| Box::new(Search::new(sim, &d, &r.spots, thrower)));
                    r.until = r.until.max(now + 1.0);
                    match search.a_tick(sim, &d, self.nav.as_deref(), thrower, kind) {
                        Found::Looking => return Flow::Running,
                        Found::At(aim, place) if flat(feet, place) <= SPOT_ARRIVE + 8.0 => r.aim = Some(aim),
                        Found::At(_, place) => {
                            // He takes the place, and whoever had it takes his
                            let own = r.spots.iter().find(|s| s.slot == thrower).map(|s| s.at);
                            r.swapped = None;
                            if let (Some(own), Some(other)) = (own, r.spots.iter_mut().find(|s| s.slot != thrower && flat(s.at, place) <= SPOT_ARRIVE)) {
                                r.swapped = Some((other.slot, other.at));
                                other.at = own;
                            }
                            let face = r.spots.first().map_or(d.centre, |s| s.face);
                            match r.spots.iter_mut().find(|s| s.slot == thrower) {
                                Some(s) => s.at = place,
                                None => r.spots.push(Spot { slot: thrower, at: place, face, pitch: false }),
                            }
                            // Looked at again once he stands there
                            search.look_again(place);
                            r.placed = true;
                            r.back_by = Some(now + STACK_LIMIT);
                            let at = place.map(|v| v.round());
                            self.say(sim, "info", &step, format!("no {label} thrown from here would do: slot {thrower} throws from {at:?}"));
                            return Flow::Running;
                        }
                        Found::Nothing => {
                            let bad = search.first_bad.filter(|_| kind == Grenade::FragGrenade);
                            if sim.players[thrower].equipped_grenade {
                                self.scripts.push(Script { slot: thrower, yaw: yaw_of(sub(d.centre, feet)), pitch: 0.0, grenade: false, fire: false, gun: true, use_key: false, back: false, ahead: false, as_he_is: false, lean: 0, keep_pace: false, reload: false });
                            }
                            // A frag that would hurt a man is called off by name
                            if let Some(bad @ (toss::Bad::Near(..) | toss::Bad::Hurts(..))) = bad {
                                return Flow::Done("skipped", bad_words(bad, &spared(sim, thrower)));
                            }
                            if let Some(why) = r.kept.take() {
                                return Flow::Done("skipped", why);
                            }
                            // Or a man stands where the plain throw would land
                            if kind == Grenade::FragGrenade {
                                let aim = throw_aim(sim, &d, thrower, kind, false);
                                let eye = thrown_from(sim, thrower, &aim);
                                let spare = spared(sim, thrower);
                                if let Some(bad) = frag_bursts(sim, thrower, eye, aim.at, aim.power).into_iter().find_map(|b| toss::burst_bars(sim, thrower, &spare, b, feet)) {
                                    return Flow::Done("skipped", bad_words(bad, &spare));
                                }
                            }
                            let at = feet.map(|v| v.round());
                            return Flow::Done("done", format!("no throw goes through the doorway from the team's side (last tried at {at:?}): the team enters without the {label}"));
                        }
                    }
                }
                let p = &sim.players[thrower];
                let aim = match r.aim {
                    Some(a) => a,
                    None => {
                        let a = throw_aim(sim, &d, thrower, kind, stock);
                        // One that is to be looked for is not settled yet
                        if !(checked && kind == Grenade::FragGrenade && r.stage == Stage::Equip) {
                            r.aim = Some(a);
                        }
                        a
                    }
                };
                let mut script = Script { slot: thrower, yaw: aim.yaw, pitch: aim.pitch, grenade: false, fire: false, gun: false, use_key: false, back: false, ahead: false, as_he_is: false, lean: 0, keep_pace: false, reload: false };
                // Leaning to throw, he holds the lean until the grenade has left the hand
                if !stock && r.released.is_none() && r.stage != Stage::Stow {
                    script.lean = aim.lean;
                }
                match r.stage {
                    Stage::Equip => {
                        if p.equipped_grenade && holding_kind(p, kind) && p.throw.is_none() && !sim.changing(thrower) {
                            // A searching team's: not with friends or a hostage in the way of it
                            if let Some(why) = self.search_bars(sim, &d, kind) {
                                self.scripts.push(Script { gun: true, ..script });
                                return Flow::Done("skipped", format!("the {label} was called off: {why}"));
                            }
                            // A frag is called off when a teammate is near where it would land (an elite team's own throw
                            // has been looked for, and is looked at again as it leaves the hand)
                            if kind == Grenade::FragGrenade && !checked {
                                // From where he will throw, leant out or not
                                let eye = if sim.blast_rules { thrown_from(sim, thrower, &aim) } else { sim.eye(thrower) };
                                let feet = sim.players[thrower].player.pos;
                                let bars = if stock {
                                    let mut own = up.to_vec();
                                    own.extend(self.team.player_man.filter(|h| !up.contains(h)));
                                    own_team_frag_bars(sim, thrower, &own, own_team_frag_line_end(sim, thrower, eye, aim.at))
                                } else {
                                    frag_bars(sim, thrower, eye, aim.at, feet)
                                };
                                if let Some(why) = bars {
                                    self.scripts.push(Script { gun: true, ..script });
                                    self.cant(now, thrower);
                                    return Flow::Done("skipped", why);
                                }
                            }
                            r.stage = Stage::Charge;
                            r.charge_began = now;
                            script.fire = true;
                        } else if p.equipped_grenade && holding_kind(p, kind) && sim.changing(thrower) {
                            // It is coming out (`Sim::reload_rules`): he waits with no key
                        } else if now > r.until {
                            if !Need::Grenade(kind).carriers(sim, up).contains(&thrower) {
                                self.cant(now, thrower);
                            }
                            return Flow::Done("skipped", format!("could not take out a {label}"));
                        } else if now - r.pressed_at >= 0.3 && p.throw.is_none() && p.reload_until.is_none() {
                            script.grenade = true;
                            r.pressed_at = now;
                        }
                    }
                    // Out of the hand before its time, it is the step's throw all the same: no other is wound up after it
                    Stage::Charge if p.throw.is_some() => {
                        r.swung = true;
                        r.stage = Stage::Swing;
                        r.until = now + SWING_LIMIT;
                    }
                    // Someone came into its way while it was wound up
                    Stage::Charge if self.search_bars(sim, &d, kind).is_some() => {
                        let why = self.search_bars(sim, &d, kind).unwrap_or_default();
                        sim.disarm_entry(&[thrower], &[]);
                        return Flow::Done("skipped", format!("the {label} was called off: {why}"));
                    }
                    Stage::Charge => {
                        // Held to nine tenths of the power: the original lets go at a power of 0.9
                        script.fire = true;
                        let held = p.charge_from.map_or(0.0, |from| now - from);
                        // The stock thrower lets go once his lean has come to rest too, early where a wall stops it
                        let frame = p.peek.filter(|k| !k.returning).map(|k| k.frame);
                        let rested = !stock || aim.lean == 0 || (frame.is_some() && r.lean_frame == frame);
                        r.lean_frame = frame;
                        if held >= (aim.power + LET_GO_PAST) * grenade::CHARGE_SECONDS && rested {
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
                // The stock thrower leans as he begins to hold the throw, and comes back after the throwing motion
                if stock && (script.fire || r.stage == Stage::Charge || (r.stage == Stage::Swing && (!r.swung || p.throw.is_some()))) {
                    script.lean = aim.lean;
                }
                if r.released.is_none() && p.throw.is_some_and(|t| t.thrown) {
                    r.released = Some(now);
                    // Par+: the rainbow_ai setting. The last look judged every man where he stood as the frag left the hand:
                    // there he stays until it goes off, and does not walk on to a place in its reach
                    if checked && kind == Grenade::FragGrenade {
                        for s in r.spots.iter_mut().chain(&mut r.stays) {
                            s.at = sim.players[s.slot].player.pos;
                        }
                    }
                    let power = p.throw.map_or(0.0, |t| t.charge);
                    let eye = sim.eye(thrower);
                    self.say(sim, "info", &step, format!("slot {thrower} threw a {label} at {:.0}% power, level at the doorway: from {:.0} along it and {:.0} out, at {:.0} along it", power * 100.0, d.across(eye), -d.depth(eye), d.across(aim.at)));
                }
                r.winding = (r.released.is_none() && matches!(r.stage, Stage::Equip | Stage::Charge | Stage::Swing)).then_some(thrower);
                // Par+: the rainbow_ai setting. A frag is looked at once more on the tick it leaves the hand
                sim.players[thrower].throw_guard = (r.winding.is_some() && checked && kind == Grenade::FragGrenade).then_some(d);
                self.scripts.push(script);
                Flow::Running
            }
            Stage::After | Stage::Post => {
                self.keep_spots(sim, r);
                // The original drops the step 2 s after a flashbang and 4 s after a frag; the stack is held
                // until the grenade has gone off too
                let live = sim.thrown.iter().any(|t| Some(t.flying.id) == r.flight.filter(|_| self.throw_checked(sim, r))) || (!self.throw_checked(sim, r) && sim.thrown.iter().any(|t| t.owner == thrower));
                let since = r.released.unwrap_or(r.began);
                if (now >= r.until && !live) || now > since + BANG_LIMIT {
                    if !self.throw_checked(sim, r) || r.went_in(sim) {
                        return Flow::Done("done", format!("a {label} went in"));
                    }
                    let short = r.burst.map_or_else(|| "was not seen to go off".to_string(), |at| format!("fell short, at {:?}", at.map(|v| v.round())));
                    // The stack holds: one more throw if he has one left, else in as without it
                    if !r.retried && kind == Grenade::Flashbang && Need::Grenade(kind).carriers(sim, up).contains(&thrower) {
                        self.say(sim, "info", &step, format!("the {label} {short}: thrown once more"));
                        r.retried = true;
                        r.stage = Stage::Equip;
                        r.until = now + EQUIP_LIMIT;
                        r.pressed_at = f32::NEG_INFINITY;
                        (r.aim, r.released, r.burst, r.back_by) = (None, None, None, None);
                        (r.search, r.flight, r.kept, r.swapped) = (None, None, None, None);
                        (r.placed, r.swung, r.through, r.looked_again) = (false, false, false, false);
                        return Flow::Running;
                    }
                    Flow::Done("done", format!("the {label} {short}: the team enters without it"))
                } else {
                    Flow::Running
                }
            }
            _ => Flow::Done("skipped", "lost its place".to_string()),
        }
    }

    /// The team's places at a grenade order's doorway, for its thrower as he is now: the opener, and the stack either side
    fn lay_stack(&mut self, sim: &Sim, up: &[usize], r: &mut Running, step: &Step) {
        let (Some(d), Some(thrower)) = (r.doorway, r.thrower) else { return };
        let ti = up.iter().position(|&s| s == thrower).unwrap_or(0);
        let oi = if self.ai == RainbowAi::Elite {
            Some(if ti + 1 < up.len() { ti + 1 } else { ti })
        } else {
            // Only a door that stands shut is opened: the leader does it, or when he throws and is not the last man,
            // the next man
            r.doors.iter().any(|&i| sim.door_states[i].open < 0.9).then_some(usize::from(ti == 0 && up.len() > 1))
        };
        let swing = r.doors.iter().any(|&i| swings_toward(sim, i, &d));
        let probe = |from: V3, dir: V3, len: f32| sim.world.body_raycast([from[0], from[1] + 60.0, from[2]], dir, len);
        let laid = room::stack_spots(&d, swing, up.len(), oi.unwrap_or(up.len()), ti, probe);
        let face = [d.centre[0], d.centre[1] + 150.0, d.centre[2]];
        r.spots = up.iter().zip(laid).filter_map(|(&slot, s)| {
            let (p, _) = s?;
            let at = spot_floor(sim, [p[0], d.centre[1], p[2]])?;
            Some(Spot { slot, at, face, pitch: false })
        }).collect();
        r.opener = oi.map(|o| up[o]);
        self.team.room = Some((d, r.doors.clone()));
        r.stage = Stage::Stack;
        r.began = sim.time;
        (r.aim, r.search, r.back_by, r.kept, r.swapped, r.winding, r.lean_frame) = (None, None, None, None, None, None, None);
        (r.placed, r.swung, r.looked_again) = (false, false, false);
        let named: Vec<&str> = r.doors.iter().map(|&i| sim.doors[i].name.as_str()).collect();
        let swings = if swing { ", the door swings out" } else { "" };
        let opens = r.opener.map_or_else(|| "no opener".to_string(), |o| format!("opener slot {o}"));
        self.say(sim, "info", step, format!("stack at the doorway {named:?} ({:.0} wide{swings}): thrower slot {thrower}, {opens}, {} of {} at spots", d.width, r.spots.len(), up.len()));
        // Those with no spot stay where they are
        self.hold_here(sim, up, Some(face));
    }

    /// The man running a grenade order says he can't, one of his two ways by a toss, to his own team. It changes nothing
    /// of what anyone does.
    fn cant(&mut self, now: f32, speaker: usize) {
        // Par+: the rainbow_ai setting. An elite team's is said once, where its order is logged
        if self.ai != RainbowAi::Elite {
            self.say_cant(now, speaker);
        }
    }

    fn say_cant(&mut self, now: f32, speaker: usize) {
        let roll = (radio_draws(now, speaker).0 * 65536.0) as u32;
        self.said.push(super::Said { line: crate::voice::Line::Cant, speaker, roll, then: None, due: 0.0, idle: false });
    }

    /// Whether this step's throw is one an elite team checks: its own, flown as it will fly. A plan's
    /// step on a team the player leads is thrown as it was before.
    fn throw_checked(&self, sim: &Sim, r: &Running) -> bool {
        // (an order of the player's is one whatever step of the plan it looks like)
        self.ai == RainbowAi::Elite && sim.blast_rules && (r.item.order || !self.team.follow)
    }

    /// Breach a door, as the original's BreachDoor does: the doorway within 350 of the point and its
    /// door (none: go to the point); the best at demolitions of those who carry a breaching charge puts it on the
    /// door from beside its handle, goes 200 back from it along the doorway's normal if that way is free, and once the go
    /// code allows sets it off; the others stay where they are. With no charge on the team: see `shot_breach`.
    #[allow(clippy::too_many_arguments)]
    fn breach(&mut self, sim: &mut Sim, up: &[usize], codes: &[f32; 4], r: &mut Running, at: V3, code: i32) -> Flow {
        let now = sim.time;
        let step = Step::BreachDoor { at, n: code };
        let held = self.order == Order::Hold;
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
                    r.thrower = ablest(sim, up.iter().copied().filter(|&s| !shotgun_only && charges(sim, s) > 0), |p| p.demolitions);
                    // With no charge only a shut door that is not automatic is shot open; else the team goes to the point.
                    // The leaf shot is such a one, put first
                    let shut = shot_leaf_first(sim, &mut r.doors);
                    if r.thrower.is_none() && !shut {
                        let Some(goal) = floor_of(sim, at) else { return Flow::Done("skipped", "the door is not shut, and no floor at the point".to_string()) };
                        (r.goal, r.plain, r.stage) = (Some(goal), true, Stage::Post);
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
        // A leaf blown away meanwhile is no longer breached: the one left is, and with none left the way is open
        if !r.plain && matches!(r.stage, Stage::Go | Stage::Place) && !r.doors.is_empty() {
            r.doors.retain(|&i| !sim.door_gone(i) && !sim.gadgets.blown.contains(&i));
            if r.doors.is_empty() {
                return Flow::Done("done", "the doorway is already open".to_string());
            }
        }
        if r.plain {
            if r.stage == Stage::Post {
                let goal = r.goal.unwrap_or(at);
                return match self.go_to(sim, up, r, goal, LEG_ARRIVE) {
                    Leg::Moving => Flow::Running,
                    Leg::Arrived if r.doorway.is_some() => Flow::Done("done", "the door is not shut: went to the point".to_string()),
                    Leg::Arrived => Flow::Done("done", "no doorway near the point: went to it".to_string()),
                    Leg::Failed => Flow::Done("skipped", "no doorway near the point, and no way to it".to_string()),
                };
            }
            return self.open_door(sim, up, r, DoorWork::Breach(at));
        }
        if let (None, Some(d)) = (r.thrower, r.doorway) {
            return self.shot_breach(sim, up, codes, r, d, at, code);
        }
        let (Some(d), Some(carrier)) = (r.doorway, r.thrower) else { return Flow::Done("skipped", "no doorway".to_string()) };
        // Down, or taken over by the player, who leaves the team's roster. Once the door is blown it matters to no one
        if r.stage != Stage::After && (!alive(sim, carrier) || !up.contains(&carrier)) {
            let taken = alive(sim, carrier);
            let why = if taken { "is the player's" } else { "is down" };
            let set = matches!(r.stage, Stage::Back | Stage::Detonate) || taken && sim.gadgets.placed.iter().any(|p| p.by == carrier && p.door.is_some_and(|i| r.doors.contains(&i)));
            if set && r.doors.iter().all(|&i| sim.door_gone(i) || sim.gadgets.blown.contains(&i)) {
                return Flow::Done("done", "the doorway is already open".to_string());
            }
            // Before he has set it, the next best of those who carry one takes his place
            let next = ablest(sim, up.iter().copied().filter(|&s| charges(sim, s) > 0), |p| p.demolitions);
            let Some(next) = next.filter(|_| !set && matches!(r.stage, Stage::Go | Stage::Place)) else {
                return Flow::Done("skipped", format!("the carrier of the charge {why}"));
            };
            r.thrower = Some(next);
            r.began = now;
            self.say(sim, "info", &step, format!("slot {carrier} {why}: slot {next} takes over the charge"));
            return Flow::Running;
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
                if held && flat(leader, goal) > LEG_ARRIVE {
                    return Flow::Running;
                }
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
                // Under `Sim::fight_on_the_move` it is the door's lock he goes to and is judged by
                let lock = sim.knobs.get(door).copied().flatten().filter(|_| self.fights_as_original(sim))
                    .map_or(c, |(lo, hi)| sim.doors[door].place(std::array::from_fn(|j| (lo[j] + hi[j]) * 0.5), 0.0));
                // (and his spot near enough that whoever has come to it is within reach of the lock)
                let out = if self.fights_as_original(sim) { room::CHARGE_REACH - SPOT_ARRIVE } else { 45.0 };
                let use_at = spot_floor(sim, [lock[0] + d.normal[0] * out, d.centre[1], lock[2] + d.normal[2] * out]).unwrap_or([lock[0], d.centre[1], lock[2]]);
                self.spots.push(Spot { slot: carrier, at: use_at, face: c, pitch: false });
                let placed = sim.gadgets.placed.iter().any(|p| p.by == carrier && p.door.is_some_and(|i| r.doors.contains(&i)));
                if placed {
                    let feet = sim.players[carrier].player.pos;
                    let back = [feet[0] + d.normal[0] * room::CHARGE_BACK, feet[1], feet[2] + d.normal[2] * room::CHARGE_BACK];
                    // With the way back not free he stays where he is
                    let to = spot_floor(sim, back).filter(|&to| leg_way(sim, feet, to) == Some(false)).unwrap_or(feet);
                    r.goal = Some(to);
                    if let Some(spot) = self.spots.iter_mut().rev().find(|s| s.slot == carrier) {
                        spot.at = to;
                    }
                    r.stage = Stage::Back;
                    r.began = now;
                    sim.release_fire(carrier);
                    self.call(sim, carrier, "chrgr");
                    self.say(sim, "info", &step, format!("slot {carrier} set the charge on door {}", sim.doors[door].name));
                    return Flow::Running;
                }
                // Par+: the rainbow_ai setting. Until the charge is on the door
                self.door_cover(sim, up, r, &d, carrier, None);
                if self.door_fight(sim, r, carrier) {
                    return Flow::Running;
                }
                // With less skill at demolitions it takes him longer: he has that time as well, and no more however often it is broken off
                if let Some(h) = sim.gadgets.hold_of(carrier).filter(|h| matches!(h.target, crate::gadget::Target::Place { .. })) {
                    r.placing = r.placing.max(h.duration);
                }
                // Held out of reach of the door, he has his whole time when the hold ends
                if held && flat(sim.players[carrier].player.pos, lock) > room::CHARGE_REACH {
                    r.began = now;
                }
                if now - r.began > PLACE_LIMIT + r.placing {
                    sim.release_fire(carrier);
                    sim.put_away_gadget(carrier);
                    return Flow::Done("skipped", format!("slot {carrier} could not put the charge on door {}", sim.doors[door].name));
                }
                let feet = sim.players[carrier].player.pos;
                if flat(feet, lock) <= room::CHARGE_REACH {
                    let kind = crate::equipment::ItemKind::Charge(crate::equipment::ChargeKind::Breaching);
                    if sim.gadgets.loadout_of(carrier).and_then(|l| l.kind()) != Some(kind) {
                        sim.gadgets.loadout(carrier).select_kind(kind);
                    }
                    let to = sub(c, sim.eye(carrier));
                    self.scripts.push(Script { slot: carrier, yaw: yaw_of(to), pitch: crate::net::bot::pitch_of(to), grenade: false, fire: false, gun: false, use_key: false, back: false, ahead: false, as_he_is: false, lean: 0, keep_pace: false, reload: false });
                    sim.gadget_tick(carrier, true, TICK, &mut self.pending);
                    // Said as the placing first really begins
                    let begun = sim.gadgets.hold_of(carrier).is_some_and(|h| matches!(h.target, crate::gadget::Target::Place { .. }));
                    if begun && !std::mem::replace(&mut r.said_placing, true) {
                        self.call(sim, carrier, "chrgp");
                    }
                }
                Flow::Running
            }
            Stage::Back | Stage::Detonate => {
                let back = r.goal.unwrap_or(sim.players[carrier].player.pos);
                if r.away.iter().all(|a| a.0 != carrier) {
                    self.spots.push(Spot { slot: carrier, at: back, face: c, pitch: false });
                }
                self.spots.extend(r.away.iter().filter(|a| alive(sim, a.0)).map(|&(slot, at, _)| Spot { slot, at, face: c, pitch: false }));
                if r.stage == Stage::Back {
                    if flat(sim.players[carrier].player.pos, back) <= SPOT_ARRIVE + 8.0 || now - r.began > BACK_LIMIT {
                        r.stage = Stage::Detonate;
                        r.arrived = Some(now);
                    }
                    return Flow::Running;
                }
                // The original AI's charge waits, before its code, while a man behind the leader is on a ladder or has
                // stopped to fight
                if self.ai == RainbowAi::Original && up.iter().skip(1).any(|&s| s != carrier && self.away_from_the_step(sim, s)) {
                    return Flow::Running;
                }
                // A go code lets it off in a hold too; with none it waits for the hold to end
                if held && !(0..4).contains(&code) {
                    return Flow::Running;
                }
                // A code taken for this step stays taken while the team gets clear
                if !r.cleared && !Self::released(codes, code, now, self.team.code_since(r.arrived.unwrap_or(now)), self.team.set_out.unwrap_or(now), sim.plan_execution, self.team.early_codes) {
                    return Flow::Running;
                }
                r.cleared = true;
                // Ours: a charge that would hurt a man of the team waits while he gets clear, and with no way clear for him
                // it is not set off
                let mut clear = true;
                for &slot in up {
                    let feet = sim.players[slot].player.pos;
                    if !alive(sim, slot) || !sim.charge_endangers(carrier, slot, feet) {
                        continue;
                    }
                    clear = false;
                    let sent = r.away.iter().position(|a| a.0 == slot);
                    if let Some(k) = sent {
                        let (_, to, since) = r.away[k];
                        if flat(feet, to) > SPOT_ARRIVE && now - since <= BACK_LIMIT {
                            continue;
                        }
                        r.away.remove(k);
                        r.tried.push((slot, to));
                    }
                    let Some(to) = clear_of_charge(sim, carrier, slot, &d, c, &r.tried) else {
                        sim.put_away_gadget(carrier);
                        return Flow::Done("skipped", format!("the charge is not set off: slot {slot} cannot get clear of it"));
                    };
                    r.away.push((slot, to, now));
                    self.say(sim, "info", &step, format!("slot {slot} gets clear of the charge"));
                }
                // In a fall or landing from one the carrier sets nothing off: the order waits
                if !clear || sim.players[carrier].plunge.holds(sim.time) {
                    return Flow::Running;
                }
                let off = flat(sim.players[carrier].player.pos, c);
                if sim.charge_rules {
                    sim.gadgets.loadout(carrier).select_kind(crate::equipment::ItemKind::Charge(crate::equipment::ChargeKind::Breaching));
                }
                let set_off = sim.detonate(carrier, &mut self.pending);
                sim.release_fire(carrier);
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

    /// The radio line `name` from the man in `slot`, at once; one a person plays says nothing
    fn call(&mut self, sim: &Sim, slot: usize, name: &str) {
        if let Some(kind) = crate::voice::kind_of(name).filter(|_| sim.players[slot].ai_played) {
            self.said.push(super::Said { line: Line::Kind(kind), speaker: slot, roll: slot as u32, then: None, due: 0.0, idle: false });
        }
    }

    /// A BreachDoor with no charge on the team, as the original has it: the team goes to the step's point, gathers (the stock
    /// team), waits for the
    /// step's go code when it has one, and then a member shoots the lock open (`shoot_lock`); with no one to shoot,
    /// the leader opens the door as a door is opened
    #[allow(clippy::too_many_arguments)]
    fn shot_breach(&mut self, sim: &mut Sim, up: &[usize], codes: &[f32; 4], r: &mut Running, d: Doorway, at: V3, code: i32) -> Flow {
        let now = sim.time;
        let door = r.doors[0];
        let c = sim.doors[door].center(0.0);
        // A door someone else has opened ends the step at once
        if r.opener.is_none() && r.lock.spent.is_empty() && (!door_is_shut(sim, door) || sim.door_gone(door) || sim.gadgets.blown.contains(&door)) {
            return Flow::Done("done", "the doorway is already open".to_string());
        }
        // The team walks to the point; one that is not on its side of the door cannot be walked to, so to before the door
        let point = *r.goal.get_or_insert_with(|| {
            floor_of(sim, at).filter(|&p| d.depth(p) < -1.0).unwrap_or_else(|| {
                let p = [c[0] + d.normal[0] * 90.0, d.centre[1], c[2] + d.normal[2] * 90.0];
                spot_floor(sim, p).unwrap_or(p)
            })
        });
        match r.stage {
            Stage::Go => {
                match self.go_to(sim, up, r, point, LEG_ARRIVE) {
                    Leg::Moving => {}
                    Leg::Failed if flat(sim.players[up[0]].player.pos, c) > 700.0 => return Flow::Done("skipped", "no way to the door".to_string()),
                    Leg::Arrived | Leg::Failed => {
                        self.hold_here(sim, up, Some(c));
                        r.stage = Stage::Stack;
                    }
                }
                Flow::Running
            }
            Stage::Stack => {
                self.hold_here(sim, up, Some(c));
                // The gathering is the stock team's, as before a throw: an elite team's is its own. And the men are waited for
                // only where they follow as the original's do, which is what brings them in
                let waits = self.ai != RainbowAi::Elite && sim.original_brain;
                let chain: Vec<usize> = up.iter().copied().filter(|s| !r.lock.left_behind.contains(s)).collect();
                if !waits || chain.iter().skip(1).all(|&s| sim.players[s].ladder.is_none()) && self.men_gathered(sim, &chain) {
                    r.stage = Stage::Detonate;
                    r.arrived = Some(now);
                } else {
                    self.leave_the_stuck(sim, &chain, r);
                }
                Flow::Running
            }
            Stage::Detonate => {
                self.hold_here(sim, up, Some(c));
                if !r.cleared && !Self::released(codes, code, now, self.team.code_since(r.arrived.unwrap_or(now)), self.team.set_out.unwrap_or(now), sim.plan_execution, self.team.early_codes) {
                    return Flow::Running;
                }
                r.cleared = true;
                r.stage = Stage::Swing;
                Flow::Running
            }
            _ => {
                // Par+: the rainbow_ai setting. Until the lock is shot
                if let Some(shooter) = r.opener.filter(|&s| alive(sim, s) && door_is_shut(sim, door)) {
                    self.door_cover(sim, up, r, &d, shooter, None);
                    if self.door_fight(sim, r, shooter) {
                        return Flow::Running;
                    }
                }
                match self.shoot_lock(sim, up, r, d, point) {
                    Shot::Going => Flow::Running,
                    Shot::Ended(what, detail) => Flow::Done(what, detail),
                    Shot::Nobody => {
                        let leader = sim.players[up[0]].player.pos;
                        r.door = Some(door);
                        r.goal = Some(door_stack_point(sim, self.nav.as_deref(), door, leader).unwrap_or(leader));
                        (r.opener, r.lock.by_hand, r.plain, r.stage) = (None, true, true, Stage::Go);
                        let why = if r.lock.spent.is_empty() { "no breaching charge and no shotgun on the team" } else { "no one can get a shot at the lock" };
                        self.say(sim, "info", &r.item.step.clone(), format!("{why}: the door is opened"));
                        Flow::Running
                    }
                }
            }
        }
    }

    /// The original's ShotgunBreach on the door `r.doors`, a tick of it: the shooter (`lock_shooter`, chosen anew when he
    /// falls, is the player's or has no spare shells) goes to within 65 of `point`, takes out its primary gun, faces the
    /// door's latch and fires while the gun has a round, unless a person is first on the line (then it waits, and every
    /// 4.4 s signals). The others stand where they are, and one of them in the line makes way. There is no time limit: it
    /// ends when the door is open. The shotgun fires every other tick (its pump). The door gives as the game's shotgun rule
    /// says: a round on the latch breaches it (`Sim::breach_door`)
    /// The shooter puts a grenade or a gadget away and reloads before he presses the trigger, and all of it waits while he is
    /// in a fight. A guard of the engine's own against standing for ever: a man who cannot get to his place, or has a person
    /// in his way, for `LEG_PATIENCE` goes to the place by the latch, then gives the door to the next man; with none left it
    /// is opened by hand
    fn shoot_lock(&mut self, sim: &mut Sim, up: &[usize], r: &mut Running, d: Doorway, point: V3) -> Shot {
        let now = sim.time;
        let step = r.item.step.clone();
        let door = r.doors[0];
        let c = sim.doors[door].center(0.0);
        let name = sim.doors[door].name.clone();
        if r.lock.door != Some(door) {
            (r.opener, r.lock) = (None, LockShot { door: Some(door), ..LockShot::default() });
        }
        if !door_is_shut(sim, door) || sim.door_gone(door) || sim.gadgets.blown.contains(&door) {
            if let Some(s) = r.opener {
                self.say(sim, "info", &step, format!("slot {s} shot the lock of door {name} open"));
            }
            return Shot::Ended("done", format!("door {name} shot open"));
        }
        if sim.locked_doors && sim.gadgets.jammed.contains(&door) {
            return Shot::Ended("skipped", format!("door {name} is jammed: no round opens it"));
        }
        // A door with no latch has nothing for a round to breach, where it is the latch that gives
        if !sim.door_destroyed && sim.knobs.get(door).copied().flatten().is_none() {
            return Shot::Nobody;
        }
        let left: Vec<usize> = up.iter().copied().filter(|s| !r.lock.spent.contains(s)).collect();
        let mut shooter = r.opener.filter(|&s| left.contains(&s) && alive(sim, s));
        if shooter.and_then(|s| shotgun_shells(sim, s)).is_none_or(|(_, spare)| spare == 0) {
            match lock_shooter(sim, &left) {
                Some(next) => {
                    let after = r.opener.map_or_else(String::new, |s| format!("slot {s} shoots no longer: "));
                    self.say(sim, "info", &step, format!("{after}slot {next} shoots the lock"));
                    let spent = std::mem::take(&mut r.lock.spent);
                    (r.opener, r.lock, shooter) = (Some(next), LockShot { door: Some(door), spent, ..LockShot::default() }, Some(next));
                }
                // What is left in his gun is still fired
                None if shooter.and_then(|s| shotgun_shells(sim, s)).is_some_and(|(loaded, _)| loaded > 0) => {}
                None => return Shot::Nobody,
            }
        }
        let Some(shooter) = shooter else { return Shot::Nobody };
        let latch = lock_point(sim, door);
        let by_latch = || spot_floor(sim, [latch[0] + d.normal[0] * room::SHOOT_STAND, d.centre[1], latch[2] + d.normal[2] * room::SHOOT_STAND]).unwrap_or([c[0], d.centre[1], c[2]]);
        if r.lock.at.is_none() {
            let own = spot_floor(sim, point).filter(|_| d.depth(point) < -1.0);
            (r.lock.by_latch, r.lock.at) = (own.is_none(), Some(own.unwrap_or_else(by_latch)));
            r.lock.headway = (f32::INFINITY, now);
        }
        let at = r.lock.at.unwrap_or(point);
        let feet = sim.players[shooter].player.pos;
        // At the step's point from within 65 of it; at the place by the latch once he stands there
        let there = if r.lock.by_latch { flat(feet, at) <= SPOT_ARRIVE + 8.0 } else { length(sub(feet, at)) <= room::SHOOT_REACH };
        if r.lock.stays.is_empty() {
            r.lock.stays = up.iter().filter(|&&s| s != shooter).map(|&slot| Spot { slot, at: sim.players[slot].player.pos, face: c, pitch: false }).collect();
        }
        if self.has_threat(shooter) {
            (r.lock.headway.1, r.lock.blocked) = (now, None);
            self.spots.extend(r.lock.stays.iter().filter(|s| s.slot != shooter && alive(sim, s.slot)).copied());
            return Shot::Going;
        }
        // The eye he fires from: he stands up to shoot
        let p = &sim.players[shooter];
        let eye = if sim.eye_heights() { sim.eye(shooter) } else { sim.eye_at(p.player.pos, false, p.peek, p.look.0) };
        // The others make way for him: one of them in his line, or against him, steps out of it
        if there {
            let line = sub(latch, eye);
            let across = [line[2], 0.0, -line[0]];
            let across = across.map(|v| v / length(across).max(1.0) * 2.0 * super::FRIEND_RADIUS);
            let back = [-line[0], 0.0, -line[2]].map(|v| v / flat(latch, eye).max(1.0) * 2.0 * super::FRIEND_RADIUS);
            let in_his_way = |p: V3| flat(p, eye) < super::elite::LOCK_CROWD + SPOT_ARRIVE || on_line(p, eye, latch, super::FRIEND_RADIUS + SPOT_ARRIVE);
            for s in &mut r.lock.stays {
                if !in_his_way(s.at) {
                    continue;
                }
                let ways = [(across, 1.0), (across, -1.0), (back, 1.0), (across, 2.0), (across, -2.0)];
                let aside = ways.into_iter().filter_map(|(way, k)| spot_floor(sim, std::array::from_fn(|j| s.at[j] + way[j] * k))).find(|&p| !in_his_way(p));
                s.at = aside.unwrap_or(s.at);
            }
        }
        self.spots.push(Spot { slot: shooter, at, face: latch, pitch: false });
        self.spots.extend(r.lock.stays.iter().filter(|s| s.slot != shooter && alive(sim, s.slot)).copied());
        if !there {
            let away = flat(feet, at);
            r.lock.blocked = None;
            // (nobody walks in a hold)
            if self.order == Order::Hold || self.held_by_fire() || away < r.lock.headway.0 - 10.0 {
                r.lock.headway = (away.min(r.lock.headway.0), now);
            } else if now - r.lock.headway.1 > LEG_PATIENCE {
                // Stuck on the way to the point he takes the place by the latch; stuck there too, the next man
                if r.lock.by_latch {
                    return self.pass_the_shot(sim, r, shooter);
                }
                (r.lock.by_latch, r.lock.at, r.lock.headway) = (true, Some(by_latch()), (f32::INFINITY, now));
            }
            return Shot::Going;
        }
        // From the point the latch cannot be hit (something solid short of it, or a round that went by it): he takes the
        // place by it. A door that takes damage gives to a round anywhere on it
        let missed = !sim.door_destroyed && sim.players[shooter].ammo < std::mem::replace(&mut r.lock.loaded, sim.players[shooter].ammo);
        if !r.lock.by_latch && (missed || !latch_in_line(sim, door, eye, latch)) {
            (r.lock.by_latch, r.lock.at, r.lock.headway) = (true, Some(by_latch()), (f32::INFINITY, now));
            return Shot::Going;
        }
        let to = sub(latch, eye);
        let mut script = Script { slot: shooter, yaw: yaw_of(to), pitch: crate::net::bot::pitch_of(to), grenade: false, fire: false, gun: false, use_key: false, back: false, ahead: false, as_he_is: false, lean: 0, keep_pace: false, reload: false };
        let p = &sim.players[shooter];
        let (other_gun, empty) = (p.arms.current != 0 && p.arms.held.len() > 1, p.ammo == 0);
        if p.equipped_grenade || p.throw.is_some_and(|t| !t.thrown) || sim.gadgets.in_hand(shooter) {
            // Whatever else is in his hand is put away before any trigger press
            sim.disarm_entry(&[shooter], &[]);
        } else if other_gun {
            // The primary gun in the hand
            if sim.players[shooter].switch_gun(now, sim.gun_handling) {
                sim.begin_change(shooter, crate::sim::arms::Hand::Gun, crate::sim::arms::Hand::Gun);
            }
        } else if empty {
            script.reload = true;
        } else if person_in_the_way(sim, &script, eye, latch) {
            // (in a hold nobody can walk out of his way, nor he to another place)
            let since = *r.lock.blocked.get_or_insert(now);
            let since = if self.order == Order::Hold { *r.lock.blocked.insert(now) } else { since };
            if now - since > LEG_PATIENCE {
                if r.lock.by_latch {
                    return self.pass_the_shot(sim, r, shooter);
                }
                (r.lock.by_latch, r.lock.at, r.lock.headway, r.lock.blocked) = (true, Some(by_latch()), (f32::INFINITY, now), None);
            }
            if now - r.pressed_at >= room::SHOOT_SIGNAL {
                r.pressed_at = now;
                self.call(sim, shooter, "mkwy");
                self.say(sim, "info", &step, format!("slot {shooter} waits: a person is in the line of fire"));
            }
        } else {
            r.lock.blocked = None;
            script.fire = (now / TICK).round() as u64 % 2 == 0;
        }
        self.scripts.push(script);
        Shot::Going
    }

    /// `shooter` could get no shot: the door is the next man's
    fn pass_the_shot(&mut self, sim: &Sim, r: &mut Running, shooter: usize) -> Shot {
        r.lock.spent.push(shooter);
        r.lock.stays.clear();
        (r.opener, r.lock.at, r.lock.by_latch, r.lock.blocked, r.lock.loaded) = (None, None, false, None, 0);
        self.say(sim, "info", &r.item.step.clone(), format!("slot {shooter} can get no shot at the lock"));
        Shot::Going
    }

    /// The gathering before a shot lock: a man of `chain` who is short of the others and comes no nearer the leader for
    /// `LEG_PATIENCE` is waited for no longer, a guard of the engine's own against standing for ever
    fn leave_the_stuck(&mut self, sim: &Sim, chain: &[usize], r: &mut Running) {
        let now = sim.time;
        let leader = sim.players[chain[0]].player.pos;
        for pair in chain.windows(2) {
            let s = pair[1];
            if self.not_closed_up(sim, pair, false, true).is_none() {
                r.lock.lags.retain(|l| l.0 != s);
                continue;
            }
            let away = length(sub(sim.players[s].player.pos, leader));
            let waits = self.order == Order::Hold || self.held_by_fire() || self.has_threat(s);
            match r.lock.lags.iter_mut().find(|l| l.0 == s) {
                None => r.lock.lags.push((s, away, now)),
                Some(l) if waits || away < l.1 - LEG_HEADWAY => (l.1, l.2) = (away.min(l.1), now),
                Some(l) if now - l.2 > LEG_PATIENCE => {
                    r.lock.left_behind.push(s);
                    self.say(sim, "info", &r.item.step.clone(), format!("slot {s} comes no nearer and is not waited for"));
                }
                Some(_) => {}
            }
        }
    }

    /// Whether the team shoots a locked door open on its way: its leader at assault and blitz, with someone to do it
    fn shoots_locks(&self, sim: &Sim, up: &[usize], r: &Running, door: usize) -> bool {
        !(r.lock.by_hand && r.lock.door == Some(door)) && self.team.mode == RoeMode::Engage && self.team.speed == RoeSpeed::Blitz && (r.opener.is_some() || lock_shooter(sim, up).is_some())
    }

    /// Clear a room, as the original's ClearRoom does: up to five sectors
    /// round the room's point (ahead, left, right and the two diagonals, 180 from it, 70 for a team
    /// of one), handed out in file order, each to the next member whose way to it is clear; one
    /// left with none follows the one ahead. It ends 3.5 s after it began once all are at theirs.
    fn clear_room(&mut self, sim: &mut Sim, up: &[usize], r: &mut Running, at: V3) -> Flow {
        let now = sim.time;
        if r.spots.is_empty() && r.stage == Stage::Go {
            let Some(centre) = floor_of(sim, at) else {
                if let Some((room, _)) = r.clear_entry {
                    sim.cleared_rooms.insert(room);
                }
                return Flow::Done("skipped", "no floor at the room's point".to_string());
            };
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
            if let (true, Some((room, _))) = (r.spots.is_empty(), r.clear_entry) {
                sim.cleared_rooms.insert(room);
                return Flow::Done("done", "no place is free in the room: cleared".to_string());
            }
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
        if let Some((room, _)) = r.clear_entry {
            // The clear made on a team's own way is over after its time, whoever has not come or called yet, once no man
            // behind the leader is on a ladder. An enemy in sight takes no man off it
            self.hold_here(sim, up, None);
            self.keep_spots(sim, r);
            let on_ladder = up.iter().skip(1).any(|&s| sim.players[s].ai_played && sim.players[s].ladder.is_some());
            if now - r.began > room::CLEAR_SECONDS && !on_ladder {
                sim.cleared_rooms.insert(room);
                return Flow::Done("done", "the room is cleared".to_string());
            }
            return Flow::Running;
        }
        let blocked: Vec<usize> = self.members.iter().filter(|m| m.blocked_since.is_some_and(|since| now - since >= CLEAR_BLOCKED)).map(|m| m.slot).collect();
        r.spots.retain(|s| !blocked.contains(&s.slot));
        self.keep_spots(sim, r);
        let there = Self::at_spots(sim, &r.spots);
        let held = now - r.began;
        if (there && held >= room::CLEAR_SECONDS) || held > CLEAR_LIMIT {
            Flow::Done("done", if there { "the room is cleared".to_string() } else { format!("not all came to their sectors in {CLEAR_LIMIT:.0} s") })
        } else {
            Flow::Running
        }
    }

    /// Whether the original AI's team is clearing a room, on its own way or by a step
    pub(super) fn clearing_a_room(&self, sim: &Sim) -> bool {
        sim.original_brain && self.ai == RainbowAi::Original
            && self.team.cur.as_ref().is_some_and(|r| r.entry_clear.is_some() || matches!(r.item.step, Step::ClearRoom { .. }))
    }

    /// Whether the team is at something a man does not stop for an enemy in: a room's clearing, a post to cover, defend
    /// or snipe from, or a room order's work. The original AI's rule only
    pub(super) fn walks_on(&self, sim: &Sim) -> bool {
        let at_work = |r: &Running| matches!(r.item.step, Step::Snipe { .. } | Step::Cover { .. } | Step::Defend { .. } | Step::GrenadeRoom { .. } | Step::BreachDoor { .. });
        self.clearing_a_room(sim)
            || sim.original_brain && self.ai == RainbowAi::Original && self.team.cur.as_ref().or(self.team.at_post.as_deref()).is_some_and(at_work)
    }

    /// Whether the man `slot` is on his way to his place in a clear the team makes on its own way: he runs
    pub(super) fn runs_to_clear(&self, sim: &Sim, slot: usize) -> bool {
        self.team.cur.as_ref().and_then(|r| r.entry_clear.as_deref())
            .and_then(|c| c.spots.iter().find(|s| s.slot == slot))
            .is_some_and(|s| !Self::at_spots(sim, std::slice::from_ref(s)))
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
                || !Self::at_spots(sim, std::slice::from_ref(s)) || sees_clear_threat(&self.members, sim, s.slot, sim.original_brain && !elite)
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
        let calls: Vec<usize> = slots.into_iter().filter(|&slot| alive(sim, slot) && !sees_clear_threat(&self.members, sim, slot, false)).collect();
        for slot in calls {
            self.team.elite_called.insert((room, slot));
            self.team.room_calls.push_back(room_clear_line(slot));
        }
    }

    /// AI ManipulateObject on a mission objective object: walk to it (rerouting after 10 s if not
    /// arrived) at the place off the walls it stands by, none ending the step; when within 200 vertical and 125 3D of eye
    /// face it and hold use until done,
    /// speaking start and completion lines
    fn work_object(&mut self, sim: &mut Sim, up: &[usize], r: &mut Running, oi: usize) -> Flow {
        let now = sim.time;
        let Some(o) = sim.gadgets.objects.get(oi) else {
            return Flow::Done("skipped", "mission object missing".to_string());
        };
        let (name, action, pos, active, done) = (o.name.clone(), o.action.clone(), o.pos, o.active, o.done);
        let worker = up[0];
        if done {
            // Said only by the man who did the work, as what was done names him
            let by = sim.gadgets.events.iter().rev().find_map(|e| match e {
                crate::gadget::GadgetEvent::ObjectDone { object, by, .. } if *object == name => Some(*by),
                _ => None,
            });
            if r.stage == Stage::After && r.worker == Some(worker) && by == Some(worker) {
                if let Some(kind) = crate::voice::mission_action_kind(&action, true) {
                    let roll = now.to_bits() ^ worker as u32;
                    self.said.push(super::Said { line: crate::voice::Line::Kind(kind), speaker: worker, roll, then: None, due: 0.0, idle: false });
                }
            }
            return Flow::Done("done", format!("object {name}"));
        }
        if o.wear.gone {
            return Flow::Done("skipped", format!("object {name} is destroyed"));
        }
        if !active {
            return Flow::Done("skipped", format!("object {name} is not active"));
        }
        let way_in = *r.way_in.get_or_insert(match self.order {
            Order::Go { point, .. } => point,
            _ => sim.players[worker].player.pos,
        });
        // Where a body can stand by it, as at a plan's point; the reach is to the object itself
        let Some(spot) = off_the_walls(sim, pos) else {
            return Flow::Done("skipped", format!("no room for a body at object {name}"));
        };
        let eye = sim.eye(worker);
        // Near it with a wall between, a press works nothing: he goes on to where he sees it
        let in_reach = (eye[1] - spot[1]).abs() < OBJECT_AI_Y && dist3(eye, pos) < crate::sim::gadgets::OBJECT_USE_REACH
            && (self.fights_as_original(sim) || sim.gadgets.objects.get(oi).is_some_and(|o| sim.object_in_sight(o, eye)));
        // A man with a terrorist to fight leaves the work: nothing done is kept, and after the fight he begins anew
        if self.has_threat(worker) {
            r.stage = Stage::Go;
            // The fight may leave him on another side of it
            r.went_back = false;
        } else if r.back {
            // There he begins again, the leg to it timed afresh
            r.back = flat(sim.players[worker].player.pos, way_in) > SNIPE_PLACED;
            if !r.back {
                (r.best, r.best_at) = (f32::INFINITY, now);
            }
        } else if in_reach && self.fights_as_original(sim) && !sim.is_working(worker) && sim.object_to_use(worker, eye, sub(pos, eye)).is_none_or(|(i, _)| i != oi)
            // (a man on the line for a moment is not the thing's own faces: he waits and presses again)
            && !sim.man_on_use_line(worker, oi, eye) {
            // In reach of it and a press would find nothing, from the far side of a thing whose own faces stop the
            // line: he would press there for good
            if r.went_back || flat(sim.players[worker].player.pos, way_in) <= SNIPE_PLACED {
                return Flow::Done("skipped", format!("no side of object {name} to press it from"));
            }
            r.stage = Stage::Go;
            (r.back, r.went_back) = (true, true);
            (r.best, r.best_at) = (f32::INFINITY, now);
        } else if in_reach {
            if r.stage != Stage::After || r.worker != Some(worker) {
                r.stage = Stage::After;
                r.worker = Some(worker);
                if let Some(kind) = crate::voice::mission_action_kind(&action, false) {
                    let roll = now.to_bits() ^ worker as u32;
                    self.said.push(super::Said { line: crate::voice::Line::Kind(kind), speaker: worker, roll, then: None, due: 0.0, idle: false });
                }
            }
            // In the posture he came in: standing up could take his eye out of reach again
            self.hold_here(sim, up, Some(pos));
            let to = sub(pos, eye);
            let use_key = sim.players[worker].use_holding || !sim.players[worker].was_use;
            self.scripts.push(Script { slot: worker, yaw: yaw_of(to), pitch: crate::net::bot::pitch_of(to), grenade: false, fire: false, gun: false, use_key, back: false, ahead: false, as_he_is: true, lean: 0, keep_pace: false, reload: false });
            return Flow::Running;
        }
        if now - r.began >= OBJECT_AI_REROUTE {
            r.began = now;
            r.goal = None;
            if let Some(m) = self.members.iter_mut().find(|m| m.slot == worker) {
                if let Some(n) = m.nav.as_mut() {
                    n.interrupt();
                }
            }
        }
        let goal = r.goal.unwrap_or_else(|| floor_of(sim, spot).unwrap_or(spot));
        r.goal = Some(goal);
        let to = if r.back { way_in } else { goal };
        if matches!(self.go_to(sim, up, r, to, SNIPE_PLACED), Leg::Failed) && r.back {
            return Flow::Done("skipped", format!("no way back to try object {name} again"));
        }
        Flow::Running
    }

    /// Breach a door, or work a named object that is one: go to it, open it, and wait for it to
    /// swing. The breaching charge is not modelled: the door is simply opened.
    fn open_door(&mut self, sim: &mut Sim, up: &[usize], r: &mut Running, work: DoorWork) -> Flow {
        let now = sim.time;
        let leader = sim.players[up[0]].player.pos;
        if r.door.is_none() && r.stage == Stage::Go {
            // A search's entry names the door it is at by its index, whatever its name is (or shares)
            let entry = self.team.search.as_ref().and_then(|s| s.entry.as_ref()).and_then(|e| e.door);
            // So does a door the team was told to stack at
            let entering = entry.or(r.way_door).filter(|_| matches!(work, DoorWork::Named(_)));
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
            if self.team.stack_first.take() == Some(door) || r.way_door == Some(door) {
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
        // A locked door at assault and blitz is shot open from where the leader stands at it
        if r.stage == Stage::Go && sim.locked_doors && sim.gadgets.locked.contains(&door) && !sim.gadgets.blown.contains(&door)
            && flat(leader, sim.doors[door].center(0.0)) <= DOOR_STAND && self.shoots_locks(sim, up, r, door)
            && let Some((way, _)) = doorway_near(sim, sim.doors[door].center(0.0), leader)
        {
            r.doors = vec![door];
            if r.lock.door != Some(door) {
                r.way_door_point = None;
            }
            let point = *r.way_door_point.get_or_insert(leader);
            self.hold_here(sim, up, Some(sim.doors[door].center(0.0)));
            match self.shoot_lock(sim, up, r, way, point) {
                Shot::Going => {}
                Shot::Ended(what, detail) => return Flow::Done(what, detail),
                Shot::Nobody => (r.opener, r.lock.by_hand) = (None, true),
            }
            return Flow::Running;
        }
        match r.stage {
            Stage::Stack => {
                self.keep_spots(sim, r);
                match stack_next(!r.spots.is_empty(), Self::at_spots(sim, &r.spots), now - r.began) {
                    StackNext::Wait => {}
                    // The man to open it has his hands at something else: the stack waits for him
                    StackNext::Open if sim.hands_at_work(up[0]) => {}
                    StackNext::Open => {
                        let doors = if r.doors.is_empty() { vec![door] } else { r.doors.clone() };
                        if sim.locked_doors && doors.iter().any(|&i| sim.gadgets.locked.contains(&i)) {
                            r.stage = Stage::Go;
                        } else {
                            for i in doors {
                                if !(sim.locked_doors && sim.gadgets.jammed.contains(&i)) && !(sim.auto_doors && sim.doors[i].auto) {
                                    sim.team_open(i, up[0]);
                                }
                            }
                            r.stage = Stage::After;
                            // From the end of the opener's motion at the door
                            r.until = now + sim.door_wait_left(up[0]) + DOOR_OPENS;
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
                    Leg::Arrived | Leg::Failed if sim.hands_at_work(up[0]) => self.hold_here(sim, up, Some(c)),
                    Leg::Arrived | Leg::Failed => {
                        self.hold_here(sim, up, Some(c));
                        if sim.locked_doors && sim.gadgets.locked.contains(&door) && !sim.gadgets.blown.contains(&door) {
                            self.press_door(sim, up[0], door);
                        } else {
                            let state = sim.door_states[door];
                            let jammed = sim.locked_doors && sim.gadgets.jammed.contains(&door);
                            let auto_door = sim.auto_doors && sim.doors[door].auto;
                            let note = if jammed { "jammed" } else if auto_door { "automatic" } else if state.opening || state.open > 0.0 { "already open" } else { "opened" };
                            if !jammed && !auto_door {
                                sim.team_open(door, up[0]);
                            }
                            r.stage = Stage::After;
                            r.until = now + sim.door_wait_left(up[0]) + DOOR_OPENS;
                            self.say(sim, "info", &r.item.step.clone(), format!("door {} {note}", sim.doors[door].name));
                        }
                    }
                }
                Flow::Running
            }
            _ => {
                self.keep_spots(sim, r);
                self.hold_here(sim, up, Some(sim.doors[door].center(0.0)));
                // He walks back off a leaf he holds up
                if sim.double_doors {
                    self.back_off_leaf(sim, up[0], door);
                }
                if now >= r.until { Flow::Done("done", format!("door {}", sim.doors[door].name)) } else { Flow::Running }
            }
        }
    }

    /// Why a searching team's grenade, thrown at this aim, must not go now (none for a team that is
    /// not searching): see `search_run::grenade_barred`
    fn search_bars(&self, sim: &Sim, d: &Doorway, kind: Grenade) -> Option<String> {
        let run = self.team.search.as_ref()?;
        // A frag thrown level at a doorway has come back off the frame or the leaf and killed the
        // men stacked there, past what its flight worked out: a searching team lets none go at one
        if kind == Grenade::FragGrenade {
            return Some("a frag can come back out of a doorway".to_string());
        }
        super::search_run::grenade_barred(sim, self.nav.as_deref()?, &run.own, d)
    }

    // ---- a search's door entries

    /// The flashbangs the men of `up` carry between them
    pub(super) fn flashes(&self, sim: &Sim, up: &[usize]) -> u32 {
        up.iter().map(|&s| carried(&sim.players[s], Grenade::Flashbang)).sum()
    }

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
        let c = sim.doors[door].center(0.0);
        let (_, inside) = self.room_behind(sim, up, door)?;
        self.queue_through(sim, up, c, inside, Some(door), entry)
    }

    /// As `queue_entry`, at the doorway at `c` into the room at `inside`; `door` none for a doorway with
    /// no door, which only a grenade is queued for
    pub(super) fn queue_through(&mut self, sim: &Sim, up: &[usize], c: V3, inside: V3, door: Option<usize>, entry: super::search::Entry) -> Option<Vec<Step>> {
        use super::search::Entry;
        if up.is_empty() {
            return None;
        }
        let first = match entry {
            Entry::Open => {
                // (the step opens the door the entry is at, by its index: see `open_door`)
                Step::ManipulateObject { name: sim.doors[door?].name.clone() }
            }
            Entry::Flash => Step::GrenadeRoom { grenade: Grenade::Flashbang, at: c, n: -1 },
            Entry::Frag => Step::GrenadeRoom { grenade: Grenade::FragGrenade, at: c, n: -1 },
            Entry::Breach => Step::BreachDoor { at: c, n: -1 },
            Entry::Barred => return None,
        };
        let steps = vec![first, Step::ClearRoom { at: inside }];
        if !(self.room_entry_on() && entry != Entry::Open) {
            self.team.queue.push_front(Queued { step: steps[1].clone(), order: true, search: false });
        }
        self.team.queue.push_front(Queued { step: steps[0].clone(), order: true, search: false });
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
        self.drop_room_order(sim, "Open and Clear");
        if let Some(r) = self.team.cur.take() {
            self.team.queue.push_front(r.into_item());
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
        if self.team.cur.as_ref().is_some_and(|r| r.item.search && mine.contains(&r.item.step)) {
            self.team.cur = None;
        }
        self.team.queue.retain(|q| !(q.search && mine.contains(&q.step)));
        self.team.held.clear();
        self.scripts.clear();
        self.spots.clear();
    }

    /// par+: rainbow_ai
    /// The steps the search has just queued, `steps`, are its own: nothing else queued yet is like them
    pub(super) fn mark_searchs(&mut self, steps: &[Step]) {
        for q in self.team.queue.iter_mut().filter(|q| q.order && steps.contains(&q.step)) {
            q.search = true;
        }
        if let Some(r) = self.team.cur.as_mut().filter(|r| r.item.order && steps.contains(&r.item.step)) {
            r.item.search = true;
        }
    }

    /// par+: rainbow_ai
    /// Whether the step under way is one the team's search queued
    pub(super) fn step_is_searchs(&self) -> bool {
        self.team.cur.as_ref().is_some_and(|r| r.item.search)
    }

    // ---- the player's orders

    /// The room orders and the posts, as the keys give them: a step of the plan's own words, aimed where the
    /// crosshair is, at the front of the queue. What to show comes back.
    /// The bar's ACTIONS order for a mission object of type `n`, for this team. The nearest object within
    /// reach of its leader, of any type but never a `~Manipulate` one, is the only one asked: it is worked
    /// when it is active, not done, and its `.mso` names that type; else the order is dropped. The leader
    /// does the work of a team watched; in the player's own team, where the player leads, the man after
    /// him does, and a team of one drops it.
    pub(super) fn order_object(&mut self, sim: &mut Sim, human: usize, n: u8) -> &'static str {
        let up = self.up(sim);
        let watched = self.members.iter().any(|m| m.slot == human);
        let leader = if watched { up.first().copied() } else { Some(human).filter(|&s| alive(sim, s)) };
        let (Some(leader), Some(_)) = (leader, up.first()) else { return "none" };
        if !sim.mission_objects {
            return "none";
        }
        let feet = sim.players[leader].player.pos;
        let nearest = sim.gadgets.objects.iter().filter(|o| !o.name.contains("~Manipulate") && !o.wear.gone).map(|o| (dist3(feet, o.pos), o))
            .filter(|(d, _)| *d <= OBJECT_ORDER_REACH).min_by(|a, b| a.0.total_cmp(&b.0));
        let kind = OBJECT_TYPES[usize::from(n.clamp(1, 7)) - 1];
        let Some((_, o)) = nearest.filter(|(_, o)| o.active && !o.done && o.mso_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(kind))) else { return "none" };
        let step = Step::ManipulateObject { name: o.name.clone() };
        self.say(sim, "ordered", &step, "Team: work a mission object");
        self.drop_room_order(sim, "Team: work a mission object");
        self.push_front(step);
        "none"
    }

    pub(super) fn order_step(&mut self, sim: &mut Sim, human: usize, look: &Look, kind: OrderKind) -> &'static str {
        let up = self.up(sim);
        let Some(&lead) = up.first() else { return "No team" };
        let feet = sim.players[human].player.pos;
        let nav = self.nav.as_deref();
        let mut snipe_here = false;
        let step = match kind {
            OrderKind::Flash | OrderKind::Frag => {
                let point = resolve_go_point(sim, nav, look.eye, look.dir, feet, look.yaw);
                // Par+: the rainbow_ai setting. A point with no doorway near it, deep in a room: the doorway he looks
                // through counts
                let through = point
                    .filter(|&at| self.ai == RainbowAi::Elite && doorway_near(sim, at, sim.players[lead].player.pos).is_none())
                    .and_then(|_| doorway_looked_through(sim, look.eye, look.dir, LOOK_THROUGH));
                let Some(at) = through.or(point) else { return "Can't go there" };
                // The original's single-player order does not look at what the team carries; with none, the step
                // is skipped when it runs
                let grenade = if kind == OrderKind::Flash { Grenade::Flashbang } else { Grenade::FragGrenade };
                Step::GrenadeRoom { grenade, n: -1, at }
            }
            OrderKind::Breach => {
                let door = door_under_crosshair(sim, look.eye, look.dir)
                    .or_else(|| sim.door_looked_at(look.eye, look.dir))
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
                let detail = format!("replaced by the order {what}");
                if let Some(why) = called_off_words(&r.item.step, &detail) {
                    also_tell(&mut self.called_off, why);
                }
                self.say(sim, "skipped", &r.item.step, detail);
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
pub(crate) mod tests;
