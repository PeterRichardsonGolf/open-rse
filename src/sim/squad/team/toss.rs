//! par+: rainbow_ai
//! An elite team's throw through a doorway: flown as the game will fly it and judged, looked for a little each tick, and
//! looked at once more on the tick it leaves the hand.

use super::*;
use crate::grenade::{self, BOUNCE_CONE};

/// The farthest a grenade's flight is followed past a pane it breaks: past the pane's own face
const PANE_STEP: f32 = 2.5;

/// The turns a worst-case bounce is tried at: the four edges of the cone a bounce is turned within, and its middle
const BOUNCE_TURNS: [Option<f32>; 5] = [None, Some(0.0), Some(std::f32::consts::FRAC_PI_2), Some(std::f32::consts::PI), Some(-std::f32::consts::FRAC_PI_2)];

/// The launch ways of one power: thrown true with each bounce turn, then as far off as the hand's spread goes to each
/// side, above and below
const WAYS: usize = BOUNCE_TURNS.len() + 4;

/// The flight ticks a search for a throw flies in one tick of the game (a flight is finished once begun)
const STEPS_A_TICK: usize = 240;

/// What working out the eye of one leant aim costs as flight ticks
const EYE_STEPS: usize = 40;

/// Why a flight will not do
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Bad {
    /// It strikes something on the team's side of the doorway, or the doorway itself
    Strikes,
    /// It does not go through the doorway, or goes off back on this side
    Short,
    /// Where it goes off a man (his slot; none: a hostage) is near, or would be hurt
    Near(Option<usize>, V3),
    Hurts(Option<usize>, V3),
}

/// Who a frag thrown by `thrower` must spare: the operatives of every team on their feet and the hostages alive, each with
/// where his eye is
pub(super) fn spared(sim: &Sim, thrower: usize) -> Vec<(Option<usize>, V3)> {
    let eye = sim.world.params().eye_height;
    let men = (0..sim.players.len()).filter(|&i| i != thrower && sim.players[i].active && alive(sim, i)).map(|i| (Some(i), sim.eye(i)));
    let hostages = hostages(sim).map(move |(_, n)| (None, [n.pos[0], n.floor + eye, n.pos[2]]));
    men.chain(hostages).collect()
}

/// The hostages alive, brought out or not, each by its number among the characters
fn hostages(sim: &Sim) -> impl Iterator<Item = (usize, &crate::sim::Npc)> {
    sim.npcs.iter().enumerate().filter(|(_, n)| n.mind.is_none() && !n.removed && !n.health.is_dead())
}

/// The man a frag going off at `burst` is near or would hurt, `thrower` standing at `feet` among them
pub(super) fn burst_bars(sim: &Sim, thrower: usize, spare: &[(Option<usize>, V3)], burst: V3, feet: V3) -> Option<Bad> {
    // A real frag keeps a man with a clear line out of all its reach
    let near = if sim.real_frags_on() { sim.frag_reach_units() } else { room::FRAG_CLEAR_NEAR };
    let close = spare.iter().filter(|m| room::frag_unsafe(burst, &[m.1], near, |a, b| grenade_clear(sim, a, b))).min_by(|a, b| dist3(a.1, burst).total_cmp(&dist3(b.1, burst)));
    if let Some(&(who, _)) = close {
        return Some(Bad::Near(who, burst));
    }
    // A hostage's body under cover that hides his head is reached all the same
    frag_hurt_at(sim, thrower, &[burst], feet)
        .map(|(i, b)| Bad::Hurts(Some(i), b))
        .or_else(|| hostages(sim).any(|(i, _)| sim.frag_would_reach_character(burst, i)).then_some(Bad::Hurts(None, burst)))
}

/// Why the frag is called off, in words
pub(super) fn bad_words(bad: Bad, spare: &[(Option<usize>, V3)]) -> String {
    let who = |w: Option<usize>| w.map_or_else(|| "a hostage".to_string(), |i| format!("slot {i}"));
    match bad {
        Bad::Strikes => "the frag was called off: it would strike on this side of the doorway".to_string(),
        Bad::Short => "the frag was called off: it would not go through the doorway".to_string(),
        Bad::Near(w, burst) => {
            let off = spare.iter().filter(|m| m.0 == w).map(|m| dist3(m.1, burst)).fold(f32::INFINITY, f32::min);
            let at = burst.map(|v| v.round());
            format!("the frag was called off: {} is {:.0} from where it would land, {at:?}", who(w), if off.is_finite() { off } else { 0.0 })
        }
        Bad::Hurts(w, burst) => {
            let at = burst.map(|v| v.round());
            format!("the frag was called off: it would hurt {} where it bursts, {at:?}", who(w))
        }
    }
}

/// Where a grenade thrown by a man crouched or not from `eye` along `dir` at `power` is after `fuse`, flown as a thrown one
/// is: with the men in its way, its thrower too once it has left him, the vehicles, and on past a pane it breaks. A bounce
/// goes off its middle by `turn`, as far as the game may turn one. With `through`, it stops as bad at anything struck
/// before it is `THROW_BACK` past the doorway. `steps` counts the ticks flown; `at` hears every point of the flight
#[allow(clippy::too_many_arguments)]
fn flight(sim: &Sim, through: Option<&Doorway>, eye: V3, dir: V3, power: f32, crouched: bool, fuse: f32, turn: Option<f32>, steps: &mut usize, at: &mut dyn FnMut(V3)) -> Result<V3, Bad> {
    let mut g = grenade::Grenade::by_hand(eye, dir, power, crouched);
    let (mut rolling, mut broken, mut crossed) = (false, Vec::<usize>::new(), false);
    at(eye);
    for tick in 0..(fuse * 60.0).round() as usize {
        *steps += 1;
        let age = tick as f32 / 60.0;
        let was = g.pos;
        let mut left = 1.0 / 60.0;
        let mut struck: Option<V3> = None;
        while left > 0.0 {
            let men = |from: V3, dir: V3, max: f32| {
                let man = if age < grenade::MEN_SKIPPED { None } else { sim.man_in_the_way(from, dir, max, None) };
                [man, sim.vehicle_face_hit(from, dir, max)].into_iter().flatten().min_by(|a, b| a.0.total_cmp(&b.0))
            };
            let gives = |gi: usize, speed: f32| !broken.contains(&gi) && sim.panes.get(gi).is_some_and(|p| grenade::glass_gives(p.kind, speed));
            let mut flying = grenade::Flight { rolling: &mut rolling, gives: &gives, stops: false, touched: false, men: &men, rng: None, turn: turn.map(|t| (BOUNCE_CONE.atan(), t)) };
            let (bounces, rest) = g.fly_original(left, &sim.world, true, &mut flying);
            let touched = flying.touched;
            if touched {
                struck = struck.or(Some(bounces.first().map_or(g.pos, |b| b.point)));
            }
            let Some(b) = bounces.iter().find(|b| b.pane.is_some()) else { break };
            let Some(gi) = b.pane else { break };
            // Past the pane it breaks, with the share of its speed it keeps
            broken.push(gi);
            let speed = length(b.incoming);
            let way = b.incoming.map(|v| v / speed.max(1.0));
            let way = turn.map_or(way, |t| crate::sim::deflect(way, BOUNCE_CONE.atan(), t));
            let keeps = speed * grenade::share_past_pane(way, b.normal);
            g.vel = way.map(|v| v * keeps);
            g.pos = std::array::from_fn(|k| b.point[k] + way[k] * PANE_STEP);
            left = rest;
        }
        at(g.pos);
        if let Some(d) = through.filter(|_| !crossed) {
            if struck.is_some_and(|p| d.depth(p) <= THROW_BACK) {
                return Err(Bad::Strikes);
            }
            if d.depth(was) <= 0.0 && d.depth(g.pos) > 0.0 {
                if !crosses(d, was, g.pos) {
                    return Err(Bad::Strikes);
                }
                crossed = true;
            }
        }
    }
    match through {
        Some(d) if !crossed || d.depth(g.pos) <= 0.0 => Err(Bad::Short),
        _ => Ok(g.pos),
    }
}

/// One launch to be judged: from where, aimed where, and by whom
#[derive(Clone, Copy)]
pub(super) struct Launch<'a> {
    pub sim: &'a Sim,
    pub d: &'a Doorway,
    pub thrower: usize,
    pub kind: Grenade,
    pub eye: V3,
    pub at: V3,
    /// Where the thrower's feet are as it goes off
    pub feet: V3,
    pub crouched: bool,
}

impl Launch<'_> {
    /// Its way `i` of `WAYS` at `power`: it goes through the doorway and, a frag, spares everyone where it goes off
    fn way(&self, i: usize, power: f32, spare: &[(Option<usize>, V3)], steps: &mut usize) -> Result<V3, Bad> {
        let way = sub(self.at, self.eye);
        let l = length(way);
        if l < 1.0 || self.d.depth(self.eye) > -THROW_BACK {
            return Err(Bad::Strikes);
        }
        let look = way.map(|v| v / l);
        let p = &self.sim.players[self.thrower];
        // The spread of the grenade in his hand standing still, or what his hand has now if that is wider
        let still = crate::sim::aim::grenade_angle(p.grenades_skill, crate::sim::aim::Pace::Stopped, self.crouched, p.hp < PLAYER_HP, false).atan();
        let wide = if p.equipped_grenade { still.max(p.aim.throw([0.0; 3]).0.atan()) } else { still };
        let (dir, turn) = match i.checked_sub(BOUNCE_TURNS.len()) {
            None => (look, BOUNCE_TURNS[i]),
            Some(k) => (crate::sim::deflect(look, wide, k as f32 * std::f32::consts::FRAC_PI_2), None),
        };
        let fuse = if self.kind == Grenade::Flashbang { grenade::ORIGINAL_FLASH_FUSE } else { grenade::original_fuse_of(None) };
        let burst = flight(self.sim, Some(self.d), self.eye, dir, power, self.crouched, fuse, turn, steps, &mut |_| {})?;
        match (self.kind == Grenade::FragGrenade).then(|| burst_bars(self.sim, self.thrower, spare, burst, self.feet)).flatten() {
            Some(bad) => Err(bad),
            None => Ok(burst),
        }
    }

    /// Every way at `power` will do; else why not
    pub(super) fn judge(&self, power: f32) -> Option<Bad> {
        let spare = spared(self.sim, self.thrower);
        (0..WAYS).find_map(|i| self.way(i, power, &spare, &mut 0).err())
    }
}

/// Whether a grenade of `kind` thrown by `thrower`, standing with his eye at `eye`, level at `at`, goes through the
/// doorway `d` and, a frag, spares everyone, at the power he holds it to and at the power he lets it go with
pub(super) fn throw_goes_in(sim: &Sim, d: &Doorway, thrower: usize, eye: V3, at: V3, kind: Grenade, hold: f32) -> bool {
    let p = &sim.players[thrower].player;
    let launch = Launch { sim, d, thrower, kind, eye, at, feet: p.pos, crouched: p.crouched };
    [hold, hold + LET_GO_PAST].into_iter().all(|power| launch.judge(power).is_none())
}

/// One aim from a place: its power, lean and point
#[derive(Clone, Copy, Debug)]
struct Candidate {
    power: f32,
    lean: i8,
    to: V3,
}

/// The man `thrower` as he would be standing at `feet`, and his eye there upright
fn stood(sim: &Sim, thrower: usize, feet: V3) -> (Player, V3) {
    let body = Player { pos: feet, ..sim.players[thrower].player };
    (body, sim.eye_at(feet, body.crouched, None, 0))
}

/// Where the eye of `body` is leant `lean` and looking at `to`
fn eye_for(sim: &Sim, body: &Player, lean: i8, to: V3) -> V3 {
    let mut eye = sim.eye_at(body.pos, body.crouched, None, 0);
    for _ in 0..if lean == 0 { 0 } else { AIM_ROUNDS } {
        eye = sim.eye_at(body.pos, body.crouched, Some(Peek::held(lean > 0, body.crouched)), crate::sim::quantize(yaw_of(sub(to, eye))));
    }
    eye
}

/// The eye a candidate leaves from, standing at `feet`: none where he cannot lean so
fn eye_of(sim: &Sim, thrower: usize, feet: V3, c: Candidate) -> Option<V3> {
    let (body, _) = stood(sim, thrower, feet);
    let eye = eye_for(sim, &body, c.lean, c.to);
    (c.lean == 0 || sim.can_lean_at(&body, c.lean > 0, crate::sim::quantize(yaw_of(sub(c.to, eye))))).then_some(eye)
}

/// Every aim there is at the doorway `d` for a man standing at `feet`, the likeliest first: at its aim points, and for a
/// frag with `fan` at more points across it and let go softer (it lands elsewhere in the room), from upright or from a
/// lean toward the doorway
fn candidates(sim: &Sim, d: &Doorway, thrower: usize, feet: V3, kind: Grenade, fan: bool) -> Vec<Candidate> {
    let (body, upright) = stood(sim, thrower, feet);
    let frag = kind == Grenade::FragGrenade;
    let mut points_of = Vec::new();
    for lean in [0i8, -1, 1] {
        let level = eye_for(sim, &body, lean, [d.centre[0], upright[1], d.centre[2]]);
        if lean != 0 && d.across(level).abs() >= d.across(upright).abs() {
            continue;
        }
        let points = std::cell::RefCell::new(Vec::new());
        room::aim_point(d, level, |_, to| {
            points.borrow_mut().push(to);
            false
        });
        let mut points = points.into_inner();
        points.extend(FAN.iter().filter(|_| fan && frag).map(|&share| {
            let off = d.width * 0.5 * share;
            [d.centre[0] + d.along[0] * off, level[1], d.centre[2] + d.along[2] * off]
        }));
        points_of.push((lean, points));
    }
    let powers = std::iter::once(room::THROW_POWER).chain(SOFTER.into_iter().filter(|_| frag));
    powers.flat_map(|power| points_of.iter().flat_map(move |(lean, points)| points.iter().map(move |&to| Candidate { power, lean: *lean, to }))).collect()
}

/// How a search for a throw stands after a tick's flying
#[derive(Debug)]
pub(super) enum Found {
    /// Not through yet
    Looking,
    /// Throw so, standing there
    At(Aim, V3),
    /// No throw from any place; why the first one looked at would not do
    Nothing,
}

/// A search for a throw under way: the places to stand at, his own first, and how far through them it has got
#[derive(Clone, Debug)]
pub(crate) struct Search {
    /// Each place, and whether it is one beside the frame, to which he must have a way
    places: std::collections::VecDeque<(V3, bool)>,
    candidates: Vec<Candidate>,
    place: V3,
    next: usize,
    /// The eye the candidate under judgement leaves from, once worked out
    eye: V3,
    /// The flight of the candidate under judgement: a power, then a way
    flown: usize,
    pub first_bad: Option<Bad>,
}

impl Search {
    /// From where he stands, then the places the stack uses, then those beside the frame
    pub(super) fn new(sim: &Sim, d: &Doorway, spots: &[Spot], thrower: usize) -> Search {
        let feet = sim.players[thrower].player.pos;
        let mut places: std::collections::VecDeque<(V3, bool)> = std::iter::once((feet, false)).collect();
        let others = throw_places(sim, d, spots, thrower).into_iter().map(|p| (p, false)).chain(beside_places(sim, d, thrower, |_| true).map(|p| (p, true)));
        for (p, beside) in others {
            if places.iter().all(|&(q, _)| flat(p, q) > SPOT_ARRIVE) {
                places.push_back((p, beside));
            }
        }
        Search { places, candidates: Vec::new(), place: feet, next: 0, eye: feet, flown: 0, first_bad: None }
    }

    /// Flies on for about `budget` flight ticks
    pub(super) fn go_on(&mut self, sim: &Sim, d: &Doorway, nav: Option<&Navigation>, thrower: usize, kind: Grenade, budget: usize) -> Found {
        let spare = spared(sim, thrower);
        let mut steps = 0;
        let crouched = sim.players[thrower].player.crouched;
        while steps < budget {
            let Some(&c) = self.candidates.get(self.next) else {
                let Some((place, beside)) = self.places.pop_front() else { return Found::Nothing };
                if beside && !grid_walks(sim, nav, sim.players[thrower].player.pos, place) {
                    // (a way looked for costs as a good many flights do)
                    steps += budget / 2;
                    continue;
                }
                (self.place, self.next, self.flown) = (place, 0, 0);
                self.candidates = candidates(sim, d, thrower, place, kind, true);
                continue;
            };
            if self.flown == 0 {
                steps += if c.lean == 0 { 0 } else { EYE_STEPS };
                match eye_of(sim, thrower, self.place, c) {
                    Some(eye) => self.eye = eye,
                    None => {
                        self.next += 1;
                        continue;
                    }
                }
            }
            let launch = Launch { sim, d, thrower, kind, eye: self.eye, at: c.to, feet: self.place, crouched };
            let power = if self.flown < WAYS { c.power } else { c.power + LET_GO_PAST };
            match launch.way(self.flown % WAYS, power, &spare, &mut steps) {
                Err(bad) => {
                    // A man in the way is told of before a wall in the way: the first of each kind
                    let spares = |b: &Bad| matches!(b, Bad::Near(..) | Bad::Hurts(..));
                    if self.first_bad.is_none() || (spares(&bad) && !self.first_bad.as_ref().is_some_and(spares)) {
                        self.first_bad = Some(bad);
                    }
                    (self.next, self.flown) = (self.next + 1, 0);
                }
                Ok(_) if self.flown + 1 < 2 * WAYS => self.flown += 1,
                Ok(_) => {
                    // The next look goes on after this one, should the move to it fail
                    (self.next, self.flown) = (self.next + 1, 0);
                    let aim = Aim { yaw: yaw_of(sub(c.to, self.eye)), pitch: 0.0, at: c.to, lean: c.lean, power: c.power };
                    return Found::At(aim, self.place);
                }
            }
        }
        Found::Looking
    }

    /// After a place that failed him once there: on with the next
    pub(super) fn leave_place(&mut self) {
        (self.candidates, self.next, self.flown) = (Vec::new(), 0, 0);
    }

    /// Looks from `place` again, first of all, once he stands there
    pub(super) fn look_again(&mut self, place: V3) {
        self.leave_place();
        self.places.push_front((place, false));
    }

    pub(super) fn give_up_place(&mut self) {
        self.leave_place();
        self.places.pop_front();
    }

    pub(super) fn a_tick(&mut self, sim: &Sim, d: &Doorway, nav: Option<&Navigation>, thrower: usize, kind: Grenade) -> Found {
        self.go_on(sim, d, nav, thrower, kind, STEPS_A_TICK)
    }
}

/// How a man standing at `feet` aims a grenade of `kind` through `d` that will do; none where no such throw is to be had
/// from there. All at once: for a look from one place
#[cfg(test)]
pub(super) fn checked_aim(sim: &Sim, d: &Doorway, thrower: usize, feet: V3, kind: Grenade, fan: bool) -> Option<Aim> {
    let crouched = sim.players[thrower].player.crouched;
    let spare = spared(sim, thrower);
    candidates(sim, d, thrower, feet, kind, fan).into_iter().find_map(|c| {
        let eye = eye_of(sim, thrower, feet, c)?;
        let launch = Launch { sim, d, thrower, kind, eye, at: c.to, feet, crouched };
        let good = [c.power, c.power + LET_GO_PAST].into_iter().all(|power| (0..WAYS).all(|i| launch.way(i, power, &spare, &mut 0).is_ok()));
        good.then(|| Aim { yaw: yaw_of(sub(c.to, eye)), pitch: 0.0, at: c.to, lean: c.lean, power: c.power })
    })
}

/// Why the frag about to leave `thrower`'s hand must stay in it: flown from the man as he stands now, at the charge he has,
/// along where he looks
pub(crate) fn release_bars(sim: &Sim, thrower: usize, d: &Doorway, charge: f32, look: V3) -> Option<String> {
    let eye = sim.eye(thrower);
    let p = &sim.players[thrower].player;
    let at = std::array::from_fn(|k| eye[k] + look[k] * 100.0);
    let launch = Launch { sim, d, thrower, kind: Grenade::FragGrenade, eye, at, feet: p.pos, crouched: p.crouched };
    launch.judge(charge).map(|bad| bad_words(bad, &spared(sim, thrower)))
}
