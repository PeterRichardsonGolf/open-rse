//! A follower's spot and its close test: the rules of the team's follow step (the man in front, the
//! spot beside him, when a follower counts as there)

use std::collections::VecDeque;

use crate::plan::{RoeMode, RoeSpeed};
use crate::sim::sweep::{self, Sweep};
use crate::sim::{Sim, TICK, dequantize};

type V3 = [f32; 3];

/// How near across a follower counts as with the man he follows while that man stands, and the
/// most height between them then
pub const CLOSE: f32 = 120.0;
pub const CLOSE_UP: f32 = 180.0;
/// How near across he stays counted as there while the man he follows is driven by his keys
pub const CLOSE_HELD: f32 = 225.0;
/// How far aside of the man in front a spot lies at the team's first level for the member right
/// behind the leader, or a hostage, or one following a hostage; and for the others
const ASIDE_NEAR: f32 = 120.0;
const ASIDE_FAR: f32 = 240.0;
/// At the team's second level, each member's spot lies this much aside per place in the file
const ASIDE_PER_PLACE: f32 = 120.0;
/// A body's radius: the test point lies this much further out than the spot
pub const RADIUS: f32 = 36.25;

/// The team's follow level by its mode and speed: 0 on Recon (no spot aside), 1 at Blitz or on
/// Escort, 2 otherwise
pub fn team_level(mode: RoeMode, speed: RoeSpeed) -> u8 {
    match (mode, speed) {
        (RoeMode::Recon, _) => 0,
        (RoeMode::Escort, _) | (_, RoeSpeed::Blitz) => 1,
        _ => 2,
    }
}

/// The side a member takes behind the man in front, from the side that man took (`front`: 0
/// behind the leader, 1 none, 2 or 3): 1 is none, 2 and 3 the two sides. The sides alternate down
/// the file; a followed hostage keeps his follower on his own side; a hostage behind the leader
/// takes none
pub fn side(level: u8, front: u8, me_hostage: bool, followed_hostage: bool) -> u8 {
    if level == 0 || front == 1 {
        return 1;
    }
    match front {
        0 => if me_hostage { 1 } else { 3 },
        3 => if followed_hostage { 3 } else { 2 },
        2 => if followed_hostage { 2 } else { 3 },
        _ => 1,
    }
}

/// How far aside of the man in front a member's spot lies, by the team's level and the member's
/// place in the file (1 right behind the leader); none at level 0
pub fn offset(level: u8, place: usize, me_hostage: bool, followed_hostage: bool) -> Option<f32> {
    match level {
        1 => Some(if place == 1 || me_hostage || followed_hostage { ASIDE_NEAR } else { ASIDE_FAR }),
        2 => Some(place as f32 * ASIDE_PER_PLACE),
        _ => None,
    }
}

/// A follower's spot beside `at`, the man in front, who goes the way `dir` (unit, x and z): on
/// side 2 along (dir z, -dir x), on side 3 along (-dir z, dir x), `off` aside at his height, when `fits`
/// passes the point a body's radius further out; else, or with no side, on the man himself. Gives
/// the spot and the side kept
pub fn spot(at: V3, dir: [f32; 2], side: u8, off: f32, mut fits: impl FnMut(V3) -> bool) -> (V3, u8) {
    let perp = match side {
        2 => [dir[1], -dir[0]],
        3 => [-dir[1], dir[0]],
        _ => return (at, 1),
    };
    let test = [at[0] + (RADIUS + off) * perp[0], at[1], at[2] + (RADIUS + off) * perp[1]];
    if !fits(test) {
        return (at, 1);
    }
    ([at[0] + off * perp[0], at[1], at[2] + off * perp[1]], side)
}

/// Whether a follower at `me` counts as at `point`, and what is kept for the next tick. While the
/// man he follows is driven by his keys (`driven`) only the distance across counts: within
/// `CLOSE`, or `CLOSE_HELD` when he was there the tick before and is not moving himself
/// (`moving`); that answer is kept. Otherwise within `CLOSE` across and `CLOSE_UP` up, and what was
/// kept stays
pub fn close(me: V3, point: V3, driven: bool, was: bool, moving: bool) -> (bool, bool) {
    let d2 = (point[0] - me[0]).powi(2) + (point[2] - me[2]).powi(2);
    if driven {
        let r = if moving || !was { CLOSE } else { CLOSE_HELD };
        let near = d2 <= r * r;
        return (near, near);
    }
    (d2 < CLOSE * CLOSE && (point[1] - me[1]).abs() < CLOSE_UP, was)
}

/// How far (3D) from the man he follows a follower runs, and how far when he ran the tick before
pub const RUN_AT: f32 = 400.0;
pub const RUN_AT_AFTER_RUN: f32 = 600.0;
/// How far the man in front walks between one breadcrumb and the next
const BREADCRUMB: f32 = 60.0;
/// A breadcrumb is reached within this much across (1.75 body radii)
const REACHED: f32 = 1.75 * RADIUS;
/// Within this much (3D) of a breadcrumb, in its room and with a clear line, a follower walks straight to it
const STRAIGHT_WITHIN: f32 = 150.0;
/// The clearance, in body radii, of the line to the man in front, of the line to a breadcrumb, and of the
/// line tested for a ledge on the way to it
const LINE_TO_MAN: f32 = 0.9;
const LINE_TO_POINT: f32 = 0.75;
const LINE_FOR_LEDGE: f32 = 0.25;
/// How often (s of the follower's own clock) a formation walk picks its mode again
const PICK_EVERY: f32 = 2.0;
/// How far (degrees) a formation walk faces to one side of its way
const HIP: f32 = 27.0;

/// Whether a follower runs: the man he follows is beyond `RUN_AT` (3D), or beyond `RUN_AT_AFTER_RUN` when he ran the tick
/// before. Running is also the switch to the plain walk
pub fn run_test(dist: f32, ran: bool) -> bool {
    dist > if ran { RUN_AT_AFTER_RUN } else { RUN_AT }
}

/// The mode of a formation walk, picked anew every `PICK_EVERY` seconds: by the team's speed, the number of men in the
/// file `n` (the leader among them) and a man's place `k` in it (0 the leader), from the mode `m` he had.
/// 0 walks straight; 1 and 2 face to one side and step to the other; 3 walks backward facing away; 4 and 5 backward with
/// a step to a side (the cautious team's)
pub fn formation_pick(speed: RoeSpeed, n: usize, k: usize, m: u8) -> u8 {
    let cycle = |m: u8| if m < 2 { m + 1 } else { 0 };
    match speed {
        RoeSpeed::Blitz => 0,
        RoeSpeed::Normal => match (n, k) {
            (1, _) => cycle(m),
            (2, 0) => if m == 0 { 2 } else { 0 },
            (2, _) => if m == 0 { 1 } else { 0 },
            (_, 0) => 0,
            (_, k) => if k % 2 == 1 { 1 } else { 2 },
        },
        RoeSpeed::Cautious => match (n, k) {
            (1, _) => cycle(m),
            (2, 0) => if m < 3 { cycle(m) } else { 0 },
            (2, _) => match m { 3 => 4, 4 => 5, _ => 3 },
            (3, 0) => 2,
            (3, 1) => 1,
            (3, _) => if m == 4 { 5 } else { 4 },
            (_, 0) => 2,
            (_, 1) => 1,
            (_, 2) => 5,
            (_, 3) => 4,
            _ => m,
        },
    }
}

/// How a follower walks: the way he faces (unit, x and z) and the keys he holds
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keys {
    pub face: [f32; 2],
    pub forward: bool,
    pub back: bool,
    pub right: bool,
    pub left: bool,
    /// The mode runs whatever the follower's own run test says
    pub run: bool,
}

/// `d` turned about the up axis by `deg` degrees (a positive turn takes +z toward +x)
fn turned(d: [f32; 2], deg: f32) -> [f32; 2] {
    let (s, c) = deg.to_radians().sin_cos();
    [d[0] * c + d[1] * s, -d[0] * s + d[1] * c]
}

fn unit(d: [f32; 2]) -> [f32; 2] {
    let l = d[0].hypot(d[1]);
    [d[0] / l, d[1] / l]
}

/// The plain walk toward `d` (the way to the target, x and z): face it, walk forward
pub fn plain_walk(d: [f32; 2]) -> Keys {
    Keys { face: unit(d), forward: true, back: false, right: false, left: false, run: false }
}

/// The formation walk of mode `mode` toward `d`: 0 as the plain walk; 1 faces 27 degrees to the left of the way and walks
/// forward stepping right; 2 the other side; 3 faces away and walks backward; 4 and 5 face away turned 27 degrees and walk
/// backward stepping right or left
pub fn formation_walk(mode: u8, d: [f32; 2]) -> Keys {
    let d = unit(d);
    let keys = |face: [f32; 2], forward: bool, right: bool, left: bool, run: bool| Keys { face: unit(face), forward, back: !forward, right, left, run };
    let away = |v: [f32; 2]| [-v[0], -v[1]];
    match mode {
        1 => keys(turned(d, -HIP), true, true, false, false),
        2 => keys(turned(d, HIP), true, false, true, false),
        3 => keys(away(d), false, false, false, true),
        4 => keys(away(turned(d, HIP)), false, true, false, true),
        5 => keys(away(turned(d, -HIP)), false, false, true, true),
        _ => plain_walk(d),
    }
}

/// The points the man in front has walked past, which a follower walks through single file when he cannot walk straight
/// to the man: one for each `BREADCRUMB` the man walks
#[derive(Clone, Debug, Default)]
pub struct Trail {
    pub points: VecDeque<V3>,
    walked: f32,
    last: Option<V3>,
}

impl Trail {
    pub fn clear(&mut self) {
        *self = Trail::default();
    }

    /// The man in front is at `at`: what he has walked since is added up, and the tick after the sum has reached
    /// `BREADCRUMB` a point is left and the sum starts again (that tick's own walk counts with the next one's). However far he
    /// got while no sum was kept, that is one point. None are left while he is not on his feet on the ground
    pub fn track(&mut self, at: V3, on_foot: bool) {
        if !on_foot {
            self.walked = 0.0;
            return;
        }
        if self.walked < BREADCRUMB {
            let last = self.last.replace(at).unwrap_or(at);
            self.walked += (at[0] - last[0]).hypot(at[2] - last[2]);
        } else {
            self.points.push_back(at);
            self.walked = 0.0;
        }
    }

    /// The way is open: the list is cleared and holds the man's own position (the walk he has made since still counts)
    pub fn reseed(&mut self, at: V3) {
        self.points.clear();
        self.points.push_back(at);
    }

    /// The man in front is up a ladder: the sum of what he has walked starts again
    pub fn break_walk(&mut self) {
        self.walked = 0.0;
    }

    /// Where a man at `me` goes for the first point he has not reached: where `stand` puts a body for it, off the walls. The
    /// reached ones are dropped; so is one no body fits at, and he does no more that tick (Err). None at the trail's end
    fn head(&mut self, me: V3, stand: impl Fn(V3) -> Option<V3>) -> Result<Option<V3>, ()> {
        while let Some(&p) = self.points.front() {
            let q = stand(p);
            if let Some(q) = q.filter(|&q| flat(q, me) > REACHED) {
                return Ok(Some(q));
            }
            self.points.pop_front();
            if q.is_none() {
                return Err(());
            }
        }
        Ok(None)
    }
}

/// What a follower keeps from one tick to the next
#[derive(Clone, Debug)]
pub struct State {
    /// The man he follows now; a change starts the follow afresh
    pub following: Option<usize>,
    /// Whether he counted as near the man (or his spot) the tick before
    pub close: bool,
    /// The side of the man in front his spot is on (1 none, 2 or 3)
    pub side: u8,
    /// The formation walk's mode, when it was picked (on his own clock), and the clock
    pub mode: u8,
    pub picked_at: f32,
    pub clock: f32,
    pub trail: Trail,
    /// The point of the trail he goes to by the route: he keeps to it until he is there
    pub routed: Option<V3>,
    /// What he held the tick before: forward, back, a run, the use key
    pub forward: bool,
    pub back: bool,
    pub ran: bool,
    pub pressed: bool,
    /// The way (a yaw) he walks toward his target this tick, which the man behind him takes his spot by; none standing
    pub way: Option<f32>,
}

impl Default for State {
    fn default() -> State {
        State { following: None, close: false, side: 1, mode: 0, picked_at: 0.0, clock: 0.0, trail: Trail::default(), routed: None, forward: false, back: false, ran: false, pressed: false, way: None }
    }
}

/// The man in front: a player's slot or a character
#[derive(Clone, Copy, Debug)]
pub struct Man {
    /// Where he stands, and the way he looks (a yaw)
    pub at: V3,
    pub view: f32,
    /// On his own feet on the ground: not in the air, climbing or on a ladder
    pub on_foot: bool,
    /// Whether he holds a move key this tick
    pub held: bool,
    /// Whether the move he makes is a run, ahead or back
    pub runs: bool,
}

impl Man {
    /// The man in the player's slot `slot`, `held` saying whether he moves where his keys for this tick are known (a man
    /// the team plays); else those of the last tick are read
    pub fn player(sim: &Sim, slot: usize, held: Option<bool>) -> Man {
        let p = &sim.players[slot];
        Man { at: p.player.pos, view: dequantize(p.look.0), on_foot: p.player.on_ground && p.climbing.is_none() && p.ladder.is_none(), held: held.unwrap_or(p.move_held), runs: matches!(p.spread_way, 0 | 7) }
    }
}

/// What a follower needs to know of the team and the man in front
pub struct Ctx<'a> {
    pub sim: &'a Sim,
    pub feet: V3,
    /// Who the man in front is (a change of him starts the follow afresh), what is known of him, the side his own spot
    /// is on, and the way he walks (a yaw) when he walks by his own route (none for the man played, or one standing: his
    /// view is taken)
    pub front: usize,
    pub man: Man,
    /// Whether the man in front is a hostage: a captive in a terrorists' file
    pub followed_hostage: bool,
    pub front_side: u8,
    pub front_way: Option<f32>,
    pub level: u8,
    pub speed: RoeSpeed,
    /// His place in the file (the leader 0) and the number of men in it
    pub place: usize,
    pub count: usize,
    /// He has stood stuck on the straight way of late: for a while he goes by the team's own route wherever that is asked
    pub no_straight: bool,
    /// Whether he runs when the man in front runs, however near (`Sim::followers_run`)
    pub followers_run: bool,
    /// The follower is a hostage: behind the leader he takes no side, and at every level of a team he stands near
    pub me_hostage: bool,
    /// Once close he stays till the man is `CLOSE_HELD` off, moving or not
    pub hold: bool,
}

/// What a follower does this tick
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// Stands, looking about
    Stand,
    /// Walks toward `target` by `keys`, running when `run`; presses use when `press`
    Walk { target: V3, keys: Keys, run: bool, press: bool },
    /// Goes to `goal` by the team's own route
    Path { goal: V3 },
}

fn line_clear(sim: &Sim, a: V3, b: V3, radius: f32) -> bool {
    sim.sht.as_ref().is_none_or(|sht| sweep::sweep_with_radius(sht, a, b, radius).clear())
}

/// Whether no wall and no shut door stands between two men at `a` and `b`, at the middle of their bodies
fn nothing_between(sim: &Sim, a: V3, b: V3) -> bool {
    let up = sweep::HEIGHT / 2.0;
    let d = dist3(a, b);
    d < 1.0 || sim.world.raycast([a[0], a[1] + up, a[2]], std::array::from_fn(|i| (b[i] - a[i]) / d), d).is_none()
}

/// Whether nothing blocks the way from `a` to `b`; a ledge may cross it
fn line_open(sim: &Sim, a: V3, b: V3, radius: f32) -> bool {
    sim.sht.as_ref().is_none_or(|sht| sweep::sweep_with_radius(sht, a, b, radius) != Sweep::Blocked)
}

fn crossing(sim: &Sim, a: V3, b: V3) -> bool {
    sim.sht.as_ref().is_some_and(|sht| sweep::sweep_with_radius(sht, a, b, LINE_FOR_LEDGE * RADIUS) == Sweep::Ledge)
}

/// Whether the test point `t` of a spot beside the man at `at` will do: in his room, on a floor within a ledge of his
/// height, and the line from him to it clear
fn spot_fits(sim: &Sim, at: V3, t: V3) -> bool {
    let room = sim.room_with_floor(at);
    room.is_some() && sim.room_with_floor(t) == room
        && sim.world.ground_at(t[0], t[2], f32::MAX).is_some_and(|y| (y - at[1]).abs() <= sweep::LEDGE)
        && line_clear(sim, at, t, 0.0)
}

fn flat(a: V3, b: V3) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

fn dist3(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The spot of a member (`place` in the file, a hostage or not, following a hostage or not) beside the man in front at `at`
/// who goes, or looks, the way `yaw` and took the side `front_side`; and the side kept (1 when none)
pub fn formation_spot(sim: &Sim, at: V3, yaw: f32, front_side: u8, level: u8, place: usize, me_hostage: bool, followed_hostage: bool) -> (V3, u8) {
    let side = side(level, front_side, me_hostage, followed_hostage);
    let dir = crate::net::bot::horizontal(yaw);
    match offset(level, place, me_hostage, followed_hostage) {
        Some(off) => spot(at, [dir[0], dir[2]], side, off, |t| spot_fits(sim, at, t)),
        None => (at, 1),
    }
}

/// The follower's tick: whether he stands, walks to the spot beside the man in front, or follows the man's trail
pub fn step(st: &mut State, c: &Ctx) -> Step {
    st.clock += TICK;
    let sim = c.sim;
    let man = c.man;
    let at = man.at;
    let me = c.feet;
    // The man in front is not the one he follows: he follows him from now on, and does no more this tick
    if st.following != Some(c.front) {
        st.following = Some(c.front);
        st.close = false;
        st.trail.clear();
        return Step::Stand;
    }
    let driven = man.held;
    let walking = st.forward || st.back;
    if c.hold && st.close && flat(me, at) <= CLOSE_HELD && (at[1] - me[1]).abs() < CLOSE_UP && nothing_between(sim, me, at) {
        return Step::Stand;
    }
    // Under the hold the man's own test is what is kept from here on
    let was = st.close && !c.hold;
    let (near, kept) = close(me, at, driven, was, walking);
    st.close = kept || c.hold && near;
    if near {
        return Step::Stand;
    }
    if (at[1] - me[1]).abs() < CLOSE_UP && line_clear(sim, me, at, LINE_TO_MAN * RADIUS) {
        // The spot beside him: on his walk's side, or his view's. The list holds the man's position
        st.trail.reseed(at);
        st.routed = None;
        let (goal, kept_side) = formation_spot(sim, at, c.front_way.unwrap_or(man.view), c.front_side, c.level, c.place, c.me_hostage, c.followed_hostage);
        st.side = kept_side;
        let (near_goal, kept) = close(me, goal, driven, st.close, walking);
        st.close = kept;
        if near_goal {
            st.close |= c.hold && near_goal;
            return Step::Stand;
        }
        return walk(st, c, goal, false, true);
    }
    // A height step or no clear line: through the points he has walked
    st.trail.track(at, man.on_foot);
    let head = match st.trail.head(me, |p| super::team::off_the_walls(sim, p)) {
        Ok(head) => head,
        Err(()) => return Step::Stand,
    };
    let point = head.unwrap_or(at);
    let press = (me[1] - point[1]).abs() > sweep::STEP && crossing(sim, me, point);
    if dist3(me, point) < STRAIGHT_WITHIN {
        // Up or down a ledge he walks straight at it, pressing use to climb; nothing else may be in the way
        if press && line_open(sim, me, point, LINE_TO_POINT * RADIUS) {
            return walk_at(st, c, point, true);
        }
        if sim.room_with_floor(me) == sim.room_with_floor(point) && line_clear(sim, me, point, LINE_TO_POINT * RADIUS) {
            return walk(st, c, point, press, false);
        }
    }
    // Further off he goes to it as a leader goes to a plan's point: nearer a wall than a body can stand he walks off it first,
    // and he walks straight, over a ledge too, unless something blocks the way; only then by the route
    if sim.sht.is_some() && st.routed != Some(point) {
        match super::team::off_the_walls(sim, me) {
            Some(out) if flat(out, me) > super::team::WALL_SLACK => return walk_at(st, c, out, false),
            _ => {}
        }
        if let Some(ledge) = super::team::leg_way(sim, me, point) {
            return walk_at(st, c, point, ledge);
        }
    }
    st.routed = Some(point);
    Step::Path { goal: point }
}

/// A walk to `target`: running when the man followed is far (and then the plain walk), by the formation walk's mode
/// otherwise; a use press (this tick or the last) makes it the plain walk too. By `Ctx::followers_run` he also runs
/// behind a man who runs, however near, by the walk he would take anyway
fn walk(st: &mut State, c: &Ctx, target: V3, press: bool, via_man: bool) -> Step {
    let me = c.feet;
    // Where the straight way is not clear to the team's own test (a door shut in it, a stair, a wall), however far off, the team's
    // own route takes him (to the man himself where it was a spot beside him, which the route's own map may not have)
    // A stair whose way the level's own file has clear is no wall
    let stair = (target[1] - me[1]).abs() > c.sim.world.params().step_up;
    let by_file = stair && c.sim.sht.is_some() && super::team::leg_way(c.sim, me, target) == Some(false);
    if c.no_straight && !press || !by_file && !super::direct_clear_within(c.sim, me, target, f32::INFINITY) {
        return Step::Path { goal: if via_man { c.man.at } else { target } };
    }
    walk_at(st, c, target, press)
}

/// `walk` with the way known to be open
fn walk_at(st: &mut State, c: &Ctx, target: V3, press: bool) -> Step {
    let me = c.feet;
    let far = run_test(dist3(me, c.man.at), st.ran);
    let press = press && !st.pressed;
    let d = [target[0] - me[0], target[2] - me[2]];
    if d[0].hypot(d[1]) < 1e-4 {
        return Step::Stand;
    }
    let keys = if far || press || st.pressed {
        plain_walk(d)
    } else {
        if st.clock - st.picked_at >= PICK_EVERY {
            st.mode = formation_pick(c.speed, c.count, c.place, st.mode);
            st.picked_at = st.clock;
        }
        formation_walk(st.mode, d)
    };
    Step::Walk { target, keys, run: far || keys.run || c.followers_run && c.man.runs, press }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{RoeMode, RoeSpeed};

    #[test]
    fn the_teams_level_is_0_on_recon_1_at_blitz_or_escort_else_2() {
        assert_eq!(team_level(RoeMode::Recon, RoeSpeed::Normal), 0);
        assert_eq!(team_level(RoeMode::Recon, RoeSpeed::Blitz), 0);
        assert_eq!(team_level(RoeMode::Engage, RoeSpeed::Blitz), 1);
        assert_eq!(team_level(RoeMode::Escort, RoeSpeed::Cautious), 1);
        assert_eq!(team_level(RoeMode::Engage, RoeSpeed::Normal), 2);
        assert_eq!(team_level(RoeMode::SilentEngage, RoeSpeed::Cautious), 2);
    }

    #[test]
    fn the_members_take_alternate_sides_down_the_file() {
        // Behind the leader (side 0 asked): side 3, or none for a hostage
        assert_eq!(side(2, 0, false, false), 3);
        assert_eq!(side(2, 0, true, false), 1);
        // Behind a member on side 3: side 2; on side 2: side 3; a followed hostage keeps the side
        assert_eq!(side(2, 3, false, false), 2);
        assert_eq!(side(2, 2, false, false), 3);
        assert_eq!(side(2, 3, false, true), 3);
        assert_eq!(side(2, 2, false, true), 2);
        // No side at level 0, or behind one with none
        assert_eq!(side(0, 3, false, false), 1);
        assert_eq!(side(1, 1, false, false), 1);
    }

    #[test]
    fn the_spot_is_120_or_240_aside_at_level_1_and_index_times_120_at_level_2() {
        assert_eq!(offset(1, 1, false, false), Some(120.0));
        assert_eq!(offset(1, 2, false, false), Some(240.0));
        assert_eq!(offset(1, 3, true, false), Some(120.0));
        assert_eq!(offset(1, 3, false, true), Some(120.0));
        assert_eq!(offset(2, 3, false, false), Some(360.0));
        assert_eq!(offset(0, 3, false, false), None);
    }

    #[test]
    fn the_spot_lies_aside_of_the_way_the_man_in_front_goes_when_the_test_point_passes() {
        let p = [100.0, 50.0, 200.0];
        // Going +z: side 3 is (-dz, dx) = (-1, 0); side 2 is (dz, -dx) = (1, 0)
        let ok = |_: [f32; 3]| true;
        assert_eq!(spot(p, [0.0, 1.0], 3, 120.0, ok), ([-20.0, 50.0, 200.0], 3));
        assert_eq!(spot(p, [0.0, 1.0], 2, 240.0, ok), ([340.0, 50.0, 200.0], 2));
        // The test point is the radius further out
        let mut asked = None;
        let _ = spot(p, [0.0, 1.0], 2, 120.0, |t| { asked = Some(t); true });
        assert_eq!(asked, Some([100.0 + 120.0 + 36.25, 50.0, 200.0]));
        // Refused, or no side: on the man himself, with no side
        assert_eq!(spot(p, [0.0, 1.0], 2, 120.0, |_| false), (p, 1));
        assert_eq!(spot(p, [0.0, 1.0], 1, 120.0, ok), (p, 1));
    }

    #[test]
    fn close_is_120_across_and_180_up_while_he_stands_and_120_then_225_while_he_is_driven() {
        let me = [0.0, 0.0, 0.0];
        // He stands: under 120 across and 180 up
        assert!(close(me, [119.0, 0.0, 0.0], false, false, false).0);
        assert!(!close(me, [120.0, 0.0, 0.0], false, false, false).0);
        assert!(!close(me, [10.0, 180.0, 0.0], false, false, false).0);
        // He is driven: 120 until close, then 225; no height test; my own moving flags keep 120
        assert!(close(me, [120.0, 500.0, 0.0], true, false, false).0);
        assert!(!close(me, [200.0, 0.0, 0.0], true, false, false).0);
        assert!(close(me, [225.0, 0.0, 0.0], true, true, false).0);
        assert!(!close(me, [226.0, 0.0, 0.0], true, true, false).0);
        assert!(!close(me, [200.0, 0.0, 0.0], true, true, true).0);
        // The result is what is kept for the next tick while he is driven
        assert_eq!(close(me, [200.0, 0.0, 0.0], true, true, false), (true, true));
        assert_eq!(close(me, [300.0, 0.0, 0.0], true, true, false), (false, false));
    }

    #[test]
    fn a_follower_runs_beyond_400_and_beyond_600_when_he_ran_the_tick_before() {
        assert!(!run_test(400.0, false));
        assert!(run_test(401.0, false));
        assert!(!run_test(600.0, true));
        assert!(run_test(601.0, true));
        assert!(!run_test(500.0, true));
    }

    #[test]
    fn the_formation_mode_is_picked_every_2_s_by_speed_count_and_rank() {
        use RoeSpeed::{Blitz, Cautious, Normal};
        // Blitz walks straight
        assert!((0..6u8).all(|m| formation_pick(Blitz, 4, 2, m) == 0));
        // Normal, three men or more: the leader straight, odd places step right, even left
        assert_eq!(formation_pick(Normal, 3, 0, 1), 0);
        assert_eq!(formation_pick(Normal, 3, 1, 0), 1);
        assert_eq!(formation_pick(Normal, 3, 2, 0), 2);
        assert_eq!(formation_pick(Normal, 6, 3, 2), 1);
        assert_eq!(formation_pick(Normal, 6, 4, 1), 2);
        // Normal, two: the leader toggles 0 and 2, the other 0 and 1; one alone cycles 0, 1, 2
        assert_eq!((formation_pick(Normal, 2, 0, 0), formation_pick(Normal, 2, 0, 2)), (2, 0));
        assert_eq!((formation_pick(Normal, 2, 1, 0), formation_pick(Normal, 2, 1, 1)), (1, 0));
        assert_eq!((formation_pick(Normal, 1, 0, 0), formation_pick(Normal, 1, 0, 1), formation_pick(Normal, 1, 0, 2)), (1, 2, 0));
        // Cautious, four or more: 2, 1, 5, 4 by place; later places keep theirs
        assert_eq!([0, 1, 2, 3].map(|k| formation_pick(Cautious, 4, k, 0)), [2, 1, 5, 4]);
        assert_eq!(formation_pick(Cautious, 5, 4, 3), 3);
        // Cautious, three: the leader 2, the next 1, the last toggles 4 and 5
        assert_eq!([0, 1].map(|k| formation_pick(Cautious, 3, k, 0)), [2, 1]);
        assert_eq!((formation_pick(Cautious, 3, 2, 4), formation_pick(Cautious, 3, 2, 5), formation_pick(Cautious, 3, 2, 0)), (5, 4, 4));
        // Cautious, two: the leader cycles 0, 1, 2; the other 3, 4, 5
        assert_eq!((formation_pick(Cautious, 2, 0, 2), formation_pick(Cautious, 2, 1, 3), formation_pick(Cautious, 2, 1, 5), formation_pick(Cautious, 2, 1, 0)), (0, 4, 3, 3));
    }

    #[test]
    fn the_formation_walks_face_27_degrees_off_the_way_and_hold_the_keys_of_the_mode() {
        let d = [0.0, 1.0];
        let (s, c) = (27.0f32.to_radians().sin(), 27.0f32.to_radians().cos());
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4;
        let k = formation_walk(0, d);
        assert!(near(k.face, d) && k.forward && !k.back && !k.right && !k.left && !k.run);
        let k = formation_walk(1, d);
        assert!(near(k.face, [-s, c]) && k.forward && k.right && !k.left && !k.run);
        let k = formation_walk(2, d);
        assert!(near(k.face, [s, c]) && k.forward && k.left && !k.right);
        let k = formation_walk(3, d);
        assert!(near(k.face, [0.0, -1.0]) && k.back && !k.forward && !k.right && !k.left && k.run);
        let k = formation_walk(4, d);
        assert!(near(k.face, [-s, -c]) && k.back && k.right && !k.left && k.run);
        let k = formation_walk(5, d);
        assert!(near(k.face, [s, -c]) && k.back && k.left && !k.right && k.run);
    }

    #[test]
    fn a_man_who_got_far_ahead_out_of_the_trail_leaves_one_point_not_one_each_tick() {
        let mut t = Trail::default();
        t.track([0.0, 0.0, 0.0], true);
        // The way was open for a while (no points are left then), and he is 500 on when it closes
        t.reseed([0.0, 0.0, 500.0]);
        for k in 0..30 {
            t.track([0.0, 0.0, 500.0 + k as f32], true);
        }
        assert_eq!(t.points.len(), 2, "his place when the way closed, and one point for the 500: {:?}", t.points);
        // Standing still he leaves none
        for _ in 0..30 {
            t.track([0.0, 0.0, 529.0], true);
        }
        assert_eq!(t.points.len(), 2);
    }

    #[test]
    fn through_a_door_the_follower_walks_the_mans_breadcrumbs() {
        let mut t = Trail::default();
        // The man walks +z 5 a tick: a point is left the tick after what he has walked reaches 60, and they lie 60 apart
        for k in 0..=100 {
            t.track([0.0, 0.0, 5.0 * k as f32], true);
        }
        let z: Vec<f32> = t.points.iter().map(|p| p[2]).collect();
        assert_eq!(z[0], 65.0);
        assert!(z.windows(2).all(|w| w[1] - w[0] == 60.0), "{z:?}");
        // On a ladder or in the air he leaves none and the sum starts again
        let n = t.points.len();
        t.track([0.0, 0.0, 700.0], false);
        t.track([0.0, 0.0, 760.0], false);
        assert_eq!(t.points.len(), n);
        // A point is reached within 63.4 across (1.75 radii) and dropped; the next one stays until it is
        let mut t = Trail::default();
        t.points.extend([[0.0, 0.0, 60.0], [0.0, 0.0, 115.0]]);
        // (1.75 radii is 63.4375: reached at exactly that, not 0.01 beyond)
        assert!(t.head([0.0, 0.0, 60.0 - 63.4375 - 0.01], Some).is_ok());
        assert_eq!(t.points.len(), 2);
        assert!(t.head([0.0, 0.0, 60.0 - 63.4375], Some).is_ok());
        assert_eq!(t.points.len(), 1);
        assert!(t.head([0.0, 0.0, 52.0], Some).is_ok());
        assert!(t.points.is_empty());
    }
}
