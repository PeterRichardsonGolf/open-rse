//! The last look before a round leaves an elite member's gun (ours). His fire rules look along the
//! line to what he aims at; a round goes along the way the gun faces as the trigger goes, anywhere
//! within its spread, which while he turns can be well off that line, and it leaves from his eye,
//! which a teammate standing against him can all but touch. So before every round (a press, each
//! tick of a held trigger, and each round of a burst under way) he looks along the way the gun
//! faces then, as wide as its spread will be, out to the first wall, and holds the round while a
//! friend or a hostage is in or near that way, or pressed against him. A burst under way he cuts
//! short with the selector, the one way a hand stops one. A member who fights or suppresses steps
//! aside first from a friend or a hostage his round could go into, and straight away from one
//! pressed against him. All of it is our own firing's: with the `fire` and `shooter` parts off he
//! fires as the original bot does.
//!
//! With the `friends` part on, none of this holds him for a friend (a round that hurts one never
//! does: see `Player::passes_friends`): he still steps aside, and fires while he does. A hostage
//! still holds him.

use super::Decision;
use crate::net::bot::{horizontal, sub};
use crate::sim::aim::{self, Pace};
use crate::sim::characters::Gait;
use crate::sim::squad::FRIEND_RADIUS;
use crate::sim::{Input, PLAYER_HP, Sim, TICK, movement};

type V3 = [f32; 3];

/// Ours: a friend or a hostage whose body stands this near a member's eye, units, across (at a
/// height his body spans), is pressed against him: about what a body standing at ease reaches from
/// its feet (`a_posed_body_stays_within_body_reach`), so a round from that eye could go into him
/// whichever way the gun faces, once he or his pose moves on a tick
pub(super) const CROWD_REACH: f32 = 70.0;

/// Ours: how far a member steps at a time from a body his round could go into, units: as far as
/// his step aside from a friend in his line
const STEP_OFF: f32 = 60.0;

/// Ours: how much wider than its spread a round is taken to go, radians (a degree): the look's
/// rounding, and a tick's turn of the body under it
const SPREAD_MARGIN: f32 = 0.0175;

/// par+: rainbow_ai
/// How far a man steps ahead of where he stands when his walk is judged against a line of fire, how far along the line it
/// is kept clear, and how far to each side of it, units
const FIRE_STEP: f32 = 60.0;
const FIRE_KEPT: f32 = 600.0;
const FIRE_WIDE: f32 = 70.0;

/// Ours: the farthest a round is followed, units: as far as the game traces a shot
const ROUND_RANGE: f32 = 20000.0;

/// Ours: the rays round the edge of the spread a friend's body is tried against, besides its middle
const EDGE_RAYS: usize = 8;

/// par+: rainbow_ai
/// Keeps the keys of `slot` out of the line of fire of one of `shooters` who has just fired: he does not walk into it,
/// and one already in it steps out sideways, to the nearer side he can walk. A line is a living man's, goes as far as
/// his bullet would and at its height; a man on a ladder or climbing is never held
pub(super) fn keep_out_of_fire(sim: &Sim, slot: usize, shooters: &[usize], input: &mut Input) {
    let me = &sim.players[slot];
    if me.ladder.is_some() || me.climbing.is_some() {
        return;
    }
    let flat_way = |v: [f32; 3]| [v[0], 0.0, -v[2]];
    let yaw = input.look().0;
    let (ahead, side) = (flat_way(movement::forward(yaw, 0.0)), flat_way(movement::right(yaw)));
    let along = i32::from(input.forward) - i32::from(input.back);
    let across = i32::from(input.right) - i32::from(input.left);
    let step: [f32; 3] = std::array::from_fn(|k| ahead[k] * along as f32 + side[k] * across as f32);
    let l = step[0].hypot(step[2]);
    let feet = me.player.pos;
    let next: Option<V3> = (l >= 0.5).then(|| std::array::from_fn(|k| feet[k] + step[k] / l * FIRE_STEP));
    let height = sim.world.params().body_height(me.player.crouched);
    let living = |s: usize| sim.players.get(s).is_some_and(|p| p.active && p.respawn_at.is_none() && p.hp > 0.0);
    for &s in shooters.iter().filter(|&&s| s != slot && living(s) && sim.just_fired(s)) {
        let p = &sim.players[s];
        let look = Input { yaw: p.look.0, pitch: p.look.1, ..Input::default() }.look();
        let f = movement::forward(look.0, look.1);
        let eye = sim.eye(s);
        let dir = [f[0], f[1], -f[2]];
        let level = dir[0].hypot(dir[2]);
        if level < 1e-3 {
            continue;
        }
        let way = [dir[0] / level, 0.0, dir[2] / level];
        let far = sim.world.shot_hit(eye, dir, FIRE_KEPT / level).map_or(FIRE_KEPT, |h| h.dist * level);
        // How far off the line's middle a place is, to its side, when the line passes through a body there
        let in_lane = |at: V3| {
            let v = sub(at, p.player.pos);
            let ahead = v[0] * way[0] + v[2] * way[2];
            let off = v[0] * way[2] - v[2] * way[0];
            let y = eye[1] + dir[1] / level * ahead;
            (ahead > 0.0 && ahead < far && off.abs() < FIRE_WIDE && y > at[1] - FIRE_WIDE && y < at[1] + height + FIRE_WIDE).then_some(off)
        };
        if let Some(off) = in_lane(feet) {
            // Only out of the player's line: a team stepping aside from its own leader's would stand at its edge for as
            // long as he fires, and he waits for them
            if p.ai_played {
                continue;
            }
            let near = if off < 0.0 { -1.0 } else { 1.0 };
            let walls = sim.sht.as_ref().filter(|_| sim.wall_strips);
            let to = [near, -near].into_iter().map(|to_side: f32| {
                let by = FIRE_WIDE - off * to_side + CROWD_REACH * 0.5;
                [feet[0] + way[2] * to_side * by, feet[1], feet[2] - way[0] * to_side * by]
            }).find(|&goal| crate::sim::nav::arrives(&sim.world, walls, feet, goal));
            if let Some(goal) = to {
                let d = sub(goal, feet);
                let l = d[0].hypot(d[2]).max(1.0);
                let (a, c) = ((d[0] * ahead[0] + d[2] * ahead[2]) / l, (d[0] * side[0] + d[2] * side[2]) / l);
                (input.forward, input.back, input.right, input.left, input.run) = (a > KEY_SHARE, a < -KEY_SHARE, c > KEY_SHARE, c < -KEY_SHARE, false);
                return;
            }
        } else if next.is_some_and(|n| in_lane(n).is_some()) {
            (input.forward, input.back, input.left, input.right) = (false, false, false, false);
        }
    }
}

/// par+: rainbow_ai
/// The share of a step a way must have along a key's direction for the key to be held (the sine of an eighth of a half turn)
const KEY_SHARE: f32 = 0.38;

/// Par+: the rainbow_ai setting. Whether a round `slot` fires this tick at `aim` would meet a face before it, looked from the eye
/// of the stance the keys give him (`crouch`). His fire rules looked from the eye he has now; a stance that stays has
/// been looked along already.
pub(super) fn stance_hides(sim: &Sim, slot: usize, crouch: bool, aim: Option<V3>) -> bool {
    let p = &sim.players[slot];
    // At the original's heights the eye sinks over a second: this tick's round leaves from where it is
    let Some(aim) = aim.filter(|_| crouch != p.player.crouched && !sim.eye_heights()) else { return false };
    let eye = sim.eye_at(p.player.pos, crouch, p.peek, p.look.0);
    !crate::sim::squad::can_hit(sim, slot, eye, aim, None)
}

/// Whether a round from `slot`'s gun this tick, the keys being `input`, could go into or near a
/// friend (another operative on his feet, the player too) or a hostage: along the way the keys'
/// look faces, from his eye, as wide as the spread the gun will have when it fires, out to the
/// first wall a bullet stops at (`blocker`)
pub(super) fn round_endangers(sim: &Sim, slot: usize, input: &Input) -> bool {
    // From the eye the keys' stance gives him, which is where the round leaves from
    let p = &sim.players[slot];
    let eye = if input.crouch == p.player.crouched || sim.eye_heights() { sim.eye(slot) } else { sim.eye_at(p.player.pos, input.crouch, p.peek, p.look.0) };
    let (yaw, pitch) = input.look();
    let f = movement::forward(yaw, pitch);
    let dir = [f[0], f[1], -f[2]];
    let half = spread_next(sim, slot, input) + pellets(sim, slot) + SPREAD_MARGIN;
    let len = sim.world.shot_hit(eye, dir, ROUND_RANGE).map_or(ROUND_RANGE, |h| h.dist);
    blocker(sim, slot, eye, dir, half, len, !sim.players[slot].spares_friends, true).is_some()
}

/// The friend or hostage a round from `eye` (`slot`'s) along the unit `dir`, anywhere within
/// `half` (radians) of it and followed `len`, could go into, the nearest first: where he stands
/// (a hostage only if `hostages_too`).
/// One pressed against him (`CROWD_REACH`); one within `FRIEND_RADIUS` of the round's way, as the
/// spread widens it; or a friend whose body, as it stands and is posed now, the round's middle or
/// the edge of its spread goes through, as the game's own hit on a body has it.
fn blocker(sim: &Sim, slot: usize, eye: V3, dir: V3, half: f32, len: f32, friends_too: bool, hostages_too: bool) -> Option<V3> {
    let widen = half.min(1.2).tan();
    let near = |(feet, height): (V3, f32)| gap(eye, feet, height) < CROWD_REACH || near_round(eye, dir, len, widen, FRIEND_RADIUS, feet, height);
    let rays = spread_rays(dir, half);
    let posed = |i: usize| rays.iter().any(|&ray| sim.body_hit(i, 0.0, eye, ray).is_some_and(|(t, _, _)| t <= len));
    let friends = friends(sim, slot).filter(|_| friends_too).filter(|&(i, feet, height)| near((feet, height)) || posed(i)).map(|(_, feet, _)| feet);
    let hostages = hostages(sim).filter(|_| hostages_too).filter(|&b| near(b)).map(|(feet, _)| feet);
    friends.chain(hostages).min_by(|a, b| flat(*a, eye).total_cmp(&flat(*b, eye)))
}

/// The friend or hostage nearest `slot`'s eye pressed against him (`CROWD_REACH` across, at a
/// height his body spans): where that one stands
pub(super) fn crowding(sim: &Sim, slot: usize) -> Option<V3> {
    let eye = sim.eye(slot);
    friends(sim, slot)
        .map(|(_, feet, height)| (feet, height))
        .chain(hostages(sim))
        .map(|(feet, height)| (feet, gap(eye, feet, height)))
        .filter(|&(_, d)| d < CROWD_REACH)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(feet, _)| feet)
}

/// A member who wants to fire at `aim` steps aside first, at a walk, `STEP_OFF` at a time, from a
/// friend or a hostage his round could go into: straight away from one pressed against him
/// (`crowding`); else across the line to `aim`, away from the nearest friend his round could go
/// into on the way there, his spread as it is (`blocker`). A hostage in that line he holds his
/// fire for, as before, and does not step round. The decision `d` is turned to that step, and
/// true returned. `yaw` is where his gun faces.
pub(super) fn step_off(sim: &Sim, slot: usize, yaw: f32, aim: V3, d: &mut Decision) -> bool {
    let feet = sim.players[slot].player.pos;
    let goal = match crowding(sim, slot) {
        Some(from) => away_from(feet, from, STEP_OFF, horizontal(yaw + 90.0)),
        None => {
            let eye = sim.eye(slot);
            let to = sub(aim, eye);
            let len = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
            let across_len = (to[0] * to[0] + to[2] * to[2]).sqrt();
            if len < 1.0 || across_len < 1.0 {
                return false;
            }
            let dir = to.map(|v| v / len);
            let half = sim.players[slot].aim.angle + SPREAD_MARGIN;
            let Some(from) = blocker(sim, slot, eye, dir, half, len, true, false) else { return false };
            // Across the line, to the side he is not on
            let across = [to[2] / across_len, 0.0, -to[0] / across_len];
            let on = (from[0] - eye[0]) * across[0] + (from[2] - eye[2]) * across[2];
            let way = if on > 0.0 { -STEP_OFF } else { STEP_OFF };
            [feet[0] + across[0] * way, feet[1], feet[2] + across[2] * way]
        }
    };
    // The step is walked straight, with no route: none he cannot walk (a wall strip's end holds a body from a point so near)
    if !crate::sim::nav::arrives(&sim.world, sim.sht.as_ref().filter(|_| sim.wall_strips), feet, goal) {
        return false;
    }
    d.goal = Some(goal);
    d.short = true;
    d.stop = false;
    d.gait = Gait::Walk;
    d.strafe = sim.players[slot].passes_friends;
    d.aside = true;
    true
}

/// Where a member at `feet` steps to get away from the body at `from`: `by` units straight away
/// from it, across the floor (to his side, `side`, a unit vector, if it stands right on him)
fn away_from(feet: V3, from: V3, by: f32, side: V3) -> V3 {
    let (dx, dz) = (feet[0] - from[0], feet[2] - from[2]);
    let d = (dx * dx + dz * dz).sqrt();
    let (ux, uz) = if d > 1.0 { (dx / d, dz / d) } else { (side[0], side[2]) };
    [feet[0] + ux * by, feet[1], feet[2] + uz * by]
}

/// Every friend but `slot`: his slot, where he stands and how tall he is
fn friends(sim: &Sim, slot: usize) -> impl Iterator<Item = (usize, V3, f32)> + '_ {
    let params = sim.world.params();
    sim.players
        .iter()
        .enumerate()
        .filter(move |(i, p)| *i != slot && p.active && p.respawn_at.is_none() && p.hp > 0.0)
        .map(move |(i, p)| (i, p.player.pos, params.body_height(p.player.crouched)))
}

/// Every hostage (a character with no mind of his own, alive): where he stands and how tall he is
fn hostages(sim: &Sim) -> impl Iterator<Item = (V3, f32)> + '_ {
    let params = sim.world.params();
    sim.npcs.iter().filter(|n| n.mind.is_none() && n.in_play() && !n.health.is_dead()).map(move |n| ([n.pos[0], n.floor, n.pos[2]], params.body_height(false)))
}

/// How far apart `a` and `b` are across the floor
fn flat(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// How far `p` is from the upright line of a body standing at `feet`, `height` tall
fn gap(p: V3, feet: V3, height: f32) -> f32 {
    let y = p[1].clamp(feet[1], feet[1] + height);
    ((p[0] - feet[0]).powi(2) + (p[1] - y).powi(2) + (p[2] - feet[2]).powi(2)).sqrt()
}

/// The unit `dir`, and `EDGE_RAYS` rays round it `half` (radians) off it
fn spread_rays(dir: V3, half: f32) -> Vec<V3> {
    // Two ways square to the round's and to each other
    let level = (dir[0] * dir[0] + dir[2] * dir[2]).sqrt();
    let a = if level > 1e-4 { [dir[2] / level, 0.0, -dir[0] / level] } else { [1.0, 0.0, 0.0] };
    let b = [dir[1] * a[2] - dir[2] * a[1], dir[2] * a[0] - dir[0] * a[2], dir[0] * a[1] - dir[1] * a[0]];
    let (c, s) = (half.cos(), half.sin());
    let mut rays = vec![dir];
    rays.extend((0..EDGE_RAYS).map(|k| {
        let turn = k as f32 * std::f32::consts::TAU / EDGE_RAYS as f32;
        let v = [0, 1, 2].map(|i| dir[i] * c + (a[i] * turn.cos() + b[i] * turn.sin()) * s);
        let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        v.map(|x| x / n)
    }));
    rays
}

/// Whether a round from `eye` along the unit `dir`, followed `len`, passes within `radius` of the
/// body at `feet` (`height` tall), widened by `widen` (the spread's tangent) for each unit it has gone
fn near_round(eye: V3, dir: V3, len: f32, widen: f32, radius: f32, feet: V3, height: f32) -> bool {
    let widest = radius + len * widen;
    // The stretch of the round whose track across the floor comes within the widest reach of him
    let across = dir[0] * dir[0] + dir[2] * dir[2];
    let (lo, hi) = if across < 1e-8 {
        (0.0, len)
    } else {
        let (fx, fz) = (feet[0] - eye[0], feet[2] - eye[2]);
        let along = (fx * dir[0] + fz * dir[2]) / across;
        let (ox, oz) = (eye[0] + dir[0] * along - feet[0], eye[2] + dir[2] * along - feet[2]);
        let off = ox * ox + oz * oz;
        if off > widest * widest {
            return false;
        }
        let half = ((widest * widest - off) / across).sqrt();
        ((along - half).max(0.0), (along + half).min(len))
    };
    if lo > hi {
        return false;
    }
    let steps = ((hi - lo) / 5.0).ceil().clamp(1.0, 4000.0) as usize;
    (0..=steps).any(|k| {
        let s = lo + (hi - lo) * k as f32 / steps as f32;
        let p = [eye[0] + dir[0] * s, eye[1] + dir[1] * s, eye[2] + dir[2] * s];
        gap(p, feet, height) < radius + s * widen
    })
}

/// The widest the spread of `slot`'s gun can be when this tick's round leaves it, radians: as it
/// is, or as the game's step of it this tick leaves it with the keys `input` (how he moves, his
/// stance either way, the trigger, how far the look turns)
fn spread_next(sim: &Sim, slot: usize, input: &Input) -> f32 {
    let p = &sim.players[slot];
    let gun = p.arms.gun();
    let handling = sim.handling();
    let moving = input.forward || input.back || input.left || input.right;
    let pace = if input.forward && input.run && !input.back { Pace::Run } else if moving { Pace::Shuffle } else { Pace::Stopped };
    let trigger = input.fire && !p.equipped_grenade;
    let wounded = p.hp < PLAYER_HP;
    [p.player.crouched, input.crouch]
        .into_iter()
        .map(|crouched| {
            let mut a = p.aim;
            if sim.spread_by_speed() && !p.equipped_grenade {
                // As fast as he goes now, or as the keys will have him go
                let walk = if sim.bloom_on_sprint { sim.own_paces(slot).walk } else { movement::ground_speed(movement::Movement::Walk) / movement::ground_speed(movement::Movement::Run) };
                let pressed = if !moving { 0.0 } else if pace == Pace::Run { sim.sprint_share(slot) } else { walk };
                let motion = sim.spread_motion(slot, input, pressed.max(p.moved_speed / sim.run_speed()), pace, crouched);
                a.step_by_speed(&gun, handling, p.spread_base.unwrap_or_else(|| aim::Aim::skill_part(aim::PLAYER_SKILL)), motion, TICK);
                return a.angle;
            }
            match p.spread_base {
                Some(base) => a.step_by(&gun, handling, base, pace, crouched, wounded, trigger, input.yaw, TICK),
                None => a.step(&gun, handling, aim::PLAYER_SKILL, pace, crouched, wounded, trigger, input.yaw, TICK),
            }
            a.angle
        })
        .fold(p.aim.angle, f32::max)
}

/// How far a shotgun's pellets go round its shot at the most, radians: none for a gun of one bullet
fn pellets(sim: &Sim, slot: usize) -> f32 {
    sim.players[slot].arms.weapon().filter(|w| sim.fires(w).1 > 1).map_or(0.0, |w| (w.pellet_spread * std::f32::consts::SQRT_2 / 100.0).atan())
}

#[cfg(test)]
mod tests;
