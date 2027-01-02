//! What stands on a destroyed thing comes down (`Sim::objects_fall`): map objects and the sensors, jammers and decoys
//! put down on them, straight to the next floor or thing that is not falling itself. Only a destruction starts it.

use super::device_break::{box_met, faces_met};
use super::*;
use crate::equipment::ChargeKind;
use crate::gadget::{turned_matrix, Fall};
use crate::mapobject::{placed, Matrix};

/// The speed a falling thing gains a second, and how much of its speed it loses a second
const GRAVITY: f32 = 980.0;
const DRAG: f32 = 0.5;
/// How much bigger than a destroyed thing's box, on each side, the box is that what falls has its place over
const REACH: f32 = 5.0;
/// The damage a thing takes itself as it lands
const LANDING: u32 = 10;
const DOWN: V3 = [0.0, -1.0, 0.0];

/// What can fall: a map object, or a remote device put down
#[derive(Clone, Copy, PartialEq)]
enum Faller {
    Object(usize),
    Puck(usize),
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn axis(m: &Matrix, k: usize) -> V3 {
    [m[k * 4], m[k * 4 + 1], m[k * 4 + 2]]
}

/// `m` with its sizes taken out: its place and turn
pub(super) fn unscaled(m: &Matrix) -> Matrix {
    let mut out = *m;
    for k in 0..3 {
        let long = dist3(axis(m, k), [0.0; 3]);
        if long > 0.0 {
            (0..3).for_each(|a| out[k * 4 + a] = m[k * 4 + a] / long);
        }
    }
    out
}

/// The sphere round a model's points, as the original makes it: on the two that are farthest apart of the least and
/// most along each axis, then grown toward each point outside it in turn
pub(super) fn bounding_sphere(points: &[V3]) -> (V3, f32) {
    let Some(&first) = points.first() else { return ([0.0; 3], 0.0) };
    let mut far = (first, first, -1.0f32);
    for k in 0..3 {
        let (least, most) = points.iter().fold((first, first), |(lo, hi), &p| (if p[k] < lo[k] { p } else { lo }, if p[k] > hi[k] { p } else { hi }));
        let apart = dist3(least, most);
        if apart > far.2 {
            far = (least, most, apart);
        }
    }
    let mut middle: V3 = std::array::from_fn(|k| (far.0[k] + far.1[k]) * 0.5);
    let mut radius = far.2 * 0.5;
    for &p in points {
        let d = dist3(p, middle);
        if d > radius {
            radius = (radius + d) * 0.5;
            middle = std::array::from_fn(|k| (radius * middle[k] + (d - radius) * p[k]) / d);
        }
    }
    (middle, radius)
}

/// The point of a model with `points` in the box `lo`.. that comes to rest: under the middle of its sphere
pub(super) fn foot_of(points: &[V3], lo: V3) -> V3 {
    let (middle, _) = bounding_sphere(points);
    [middle[0], lo[1], middle[2]]
}

/// Whether two boxes, each in the space of a matrix that only turns and moves it, overlap
pub(super) fn boxes_meet(a: (&Matrix, (V3, V3)), b: (&Matrix, (V3, V3))) -> bool {
    let middle = |(m, (lo, hi)): (&Matrix, (V3, V3))| placed(m, std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5));
    let half = |(lo, hi): (V3, V3)| -> V3 { std::array::from_fn(|k| (hi[k] - lo[k]) * 0.5) };
    let (of_a, of_b): ([V3; 3], [V3; 3]) = (std::array::from_fn(|k| axis(a.0, k)), std::array::from_fn(|k| axis(b.0, k)));
    let (half_a, half_b) = (half(a.1), half(b.1));
    let apart: V3 = {
        let (p, q) = (middle(a), middle(b));
        std::array::from_fn(|k| q[k] - p[k])
    };
    let crossed = of_a.iter().flat_map(|&u| of_b.iter().map(move |&v| cross(u, v)));
    of_a.iter().copied().chain(of_b.iter().copied()).chain(crossed).all(|along| {
        let reach: f32 = (0..3).map(|k| half_a[k] * dot(of_a[k], along).abs() + half_b[k] * dot(of_b[k], along).abs()).sum();
        dot(apart, along).abs() <= reach
    })
}

/// Where in the tick a fall's cause stands, which says what takes its first step in that same tick
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum FallsFrom {
    /// A man's own shot or charge
    #[default]
    Man,
    /// A grenade thrown at this time
    Thrown(f32),
    /// A proximity mine
    Mine,
    /// A thing in the walk over what is falling
    Walk,
}

/// A thing as the search for what falls sees it
struct Stand {
    /// Its place and turn
    at: Matrix,
    bounds: (V3, V3),
    room: Option<u32>,
}

impl Sim {
    /// Where object `k` stands now, whole or broken: where its record puts it, less what it has fallen
    pub fn object_matrix(&self, k: usize, broken: bool) -> Matrix {
        let o = &self.objects[k];
        let mut m = o.broken_at.filter(|_| broken).unwrap_or(o.at);
        m[13] += self.object_states.get(k).map_or(0.0, |s| s.fallen);
        m
    }

    /// How far object `k` has come down (nothing or less)
    pub fn object_fallen(&self, k: usize) -> f32 {
        self.object_states.get(k).map_or(0.0, |s| s.fallen)
    }

    /// Whether object `k` is coming down
    pub fn object_falling(&self, k: usize) -> bool {
        self.object_states.get(k).is_some_and(|s| s.fall.is_some() && s.stage < crate::collision::GONE)
    }

    /// Whether remote device `i` is coming down
    pub fn puck_falling(&self, i: usize) -> bool {
        self.gadgets.pucks.get(i).is_some_and(|p| p.fall.is_some())
    }

    /// Object `k`, down by `dy` from where it was
    fn move_object(&mut self, k: usize, dy: f32) {
        self.object_states[k].fallen += dy;
        if let Some(fall) = self.object_states[k].fall.as_mut() {
            fall.foot[1] += dy;
        }
        self.world.move_object(k, dy);
    }

    /// How far down the objects have come, as a server says it: those that have, by rising number
    pub fn apply_object_falls(&mut self, falls: &[(u16, f32)]) {
        let mut said = falls.iter().peekable();
        for k in 0..self.object_states.len() {
            let fallen = said.next_if(|f| f.0 as usize == k).map_or(0.0, |f| f.1);
            let dy = fallen - self.object_states[k].fallen;
            if self.map_objects && dy != 0.0 {
                self.move_object(k, dy);
            }
        }
    }

    fn stand(&mut self, what: Faller) -> Option<(Stand, V3)> {
        match what {
            Faller::Object(k) => {
                let state = *self.object_states.get(k)?;
                let stage = state.stage.min(1);
                let bounds = state.bounds[stage]?;
                let at = unscaled(&self.object_matrix(k, stage == 1));
                Some((Stand { at, bounds, room: self.objects[k].room }, state.feet[stage]))
            }
            Faller::Puck(i) => {
                let (_, model) = self.puck_stand(i)?;
                let p = &self.gadgets.pucks[i];
                let (pos, at) = (p.pos, turned_matrix(p.pos, p.turn()));
                Some((Stand { at, bounds: model.bounds, room: self.flash_room(pos, None) }, model.foot))
            }
        }
    }

    /// The blast of a grenade that has flown `age` seconds, the `dt` of this tick among them. Half a tick later, so
    /// that what is put down in the tick of its throw is no newer than it
    pub(super) fn thrown_at(&self, age: f32, dt: f32) -> FallsFrom {
        FallsFrom::Thrown(self.time - age + dt * 1.5)
    }

    /// The thing that stood with its model's box `bounds` at `at` in `room` is going: what stands on it starts to
    /// fall, and what stands on that, all at once
    pub(super) fn start_falls_over(&mut self, at: &Matrix, bounds: (V3, V3), room: Option<u32>) {
        if !self.objects_fall {
            return;
        }
        let at = unscaled(at);
        let grown = (bounds.0.map(|x| x - REACH), bounds.1.map(|x| x + REACH));
        // The first added to the room first: the map's objects, then what was put down since
        let things: Vec<Faller> = (0..self.objects.len()).map(Faller::Object).chain((0..self.gadgets.pucks.len()).map(Faller::Puck)).collect();
        for what in things {
            let (falling, gone) = match what {
                Faller::Object(k) => (self.object_states[k].fall.is_some(), self.object_states[k].stage >= crate::collision::GONE),
                Faller::Puck(i) => (self.gadgets.pucks[i].fall.is_some(), false),
            };
            if falling || gone || (matches!(what, Faller::Object(_)) && !self.map_objects) {
                continue;
            }
            let Some((other, foot)) = self.stand(what) else { continue };
            if room.zip(other.room).is_some_and(|(a, b)| a != b) {
                continue;
            }
            let d: V3 = std::array::from_fn(|k| other.at[12 + k] - at[12 + k]);
            let over: V3 = std::array::from_fn(|k| dot(d, axis(&at, k)));
            let within = over[1] >= 0.0 && [0, 2].into_iter().all(|k| over[k] >= grown.0[k] && over[k] <= grown.1[k]);
            if !within || !boxes_meet((&at, grown), (&other.at, other.bounds)) {
                continue;
            }
            // What is newer than the cause has been passed by in this tick
            let wait = match self.falls_from {
                FallsFrom::Man => matches!(what, Faller::Puck(_)),
                FallsFrom::Mine => true,
                FallsFrom::Thrown(at) => matches!(what, Faller::Puck(i) if self.gadgets.pucks[i].made > at),
                FallsFrom::Walk => false,
            };
            let fall = Some(Fall { speed: 0.0, foot: placed(&other.at, foot), wait });
            match what {
                Faller::Object(k) => self.object_states[k].fall = fall,
                Faller::Puck(i) => self.gadgets.pucks[i].fall = fall,
            }
            self.start_falls_over(&other.at, other.bounds, other.room);
        }
    }

    /// How far under `foot`, no more than `length`, the first thing is that stops the fall of `what`
    fn fall_ray(&mut self, what: Faller, foot: V3, length: f32, room: Option<u32>) -> Option<f32> {
        // Out of the ray: itself, all that are falling, and all that are gone
        let out: Vec<usize> = (0..self.object_states.len())
            .filter(|&k| what == Faller::Object(k) || self.object_states[k].fall.is_some() || self.object_states[k].stage >= crate::collision::GONE)
            .collect();
        for &k in &out {
            self.world.set_object_ray(k, false);
        }
        let below = [foot[0], foot[1] - length, foot[2]];
        let rooms = room.and_then(|r| self.visibility.rooms_along(&[r], &[], foot, below, &[]));
        let mut nearest = self.world.fall_hit(foot, length, rooms.as_deref());
        for &k in out.iter().filter(|&&k| self.object_states[k].stage < crate::collision::GONE) {
            self.world.set_object_ray(k, true);
        }
        let mut met = |t: Option<f32>| {
            if let Some(t) = t.filter(|&t| t <= length) {
                nearest = Some(nearest.map_or(t, |n: f32| n.min(t)));
            }
        };
        for i in 0..self.gadgets.pucks.len() {
            if what == Faller::Puck(i) || self.gadgets.pucks[i].fall.is_some() {
                continue;
            }
            if let Some((m, model)) = self.puck_stand(i) {
                met(box_met(&m, model.bounds, foot, DOWN));
            }
        }
        for i in 0..self.gadgets.placed.len() {
            if let Some((m, model)) = self.charge_stand(i) {
                met(if self.gadgets.placed[i].kind == ChargeKind::Breaching { faces_met(&m, &model.faces, foot, DOWN) } else { box_met(&m, model.bounds, foot, DOWN) });
            }
        }
        for o in self.gadgets.objects.iter().filter(|o| !o.wear.gone) {
            let Some(body) = &o.body else { continue };
            let m = turned_matrix(o.pos, o.turn);
            for face in &body.faces {
                let [a, b, c] = face.map(|p| placed(&m, p));
                met(crate::combat::ray_triangle(foot, DOWN, a, b, c));
            }
        }
        nearest
    }

    /// One tick of the fall `fall` of `what` in `room`: how far down it goes, how it falls on, and where under its
    /// old foot it landed, if it did
    fn fall_step(&mut self, what: Faller, fall: Fall, room: Option<u32>, dt: f32) -> (f32, f32, Option<V3>) {
        // By the speed from before this tick
        let step = fall.speed * dt;
        let speed = fall.speed - GRAVITY * dt - DRAG * fall.speed * dt;
        if step < 0.0 {
            if let Some(d) = self.fall_ray(what, fall.foot, -step, room) {
                // Its foot rests on what was met
                return (-d, speed, Some([fall.foot[0], fall.foot[1] - d, fall.foot[2]]));
            }
        }
        (step, speed, None)
    }

    pub(super) fn fall_tick(&mut self, dt: f32, ev: &mut Vec<Event>) {
        if !self.objects_fall {
            return;
        }
        // Newest first: the devices, then the map's objects from the last of its file. One destroyed by a landing
        // starts to fall only what is still to be stepped, or what has been passed and steps next tick
        self.falls_from = FallsFrom::Walk;
        for i in (0..self.gadgets.pucks.len()).rev() {
            let Some(fall) = self.gadgets.pucks.get(i).and_then(|p| p.fall) else { continue };
            if fall.wait {
                self.gadgets.pucks[i].fall = Some(Fall { wait: false, ..fall });
                continue;
            }
            let room = self.flash_room(self.gadgets.pucks[i].pos, None);
            let (dy, speed, landed) = self.fall_step(Faller::Puck(i), fall, room, dt);
            let p = &mut self.gadgets.pucks[i];
            p.pos[1] += dy;
            p.fall = landed.is_none().then_some(Fall { speed, foot: [fall.foot[0], fall.foot[1] + dy, fall.foot[2]], wait: false });
            if let Some(at) = landed {
                ev.push(Event::Log(format!("t={:.2} remote {:?} of player {} landed at height {:.0}", self.time, p.kind, p.by, p.pos[1])));
                self.harm_puck(i, LANDING, at, ev);
            }
        }
        for k in (0..self.object_states.len()).rev() {
            let state = self.object_states[k];
            let Some(fall) = state.fall.filter(|_| state.stage < crate::collision::GONE && self.map_objects) else { continue };
            if fall.wait {
                self.object_states[k].fall = Some(Fall { wait: false, ..fall });
                continue;
            }
            let (dy, speed, landed) = self.fall_step(Faller::Object(k), fall, self.objects[k].room, dt);
            self.object_states[k].fall = Some(Fall { speed, ..fall });
            if let Some(at) = landed {
                // Hurt before it is down and while it is still marked as falling
                let by = self.occupant(usize::MAX);
                self.harm_object(k, LANDING, at, false, by, ev);
            }
            self.move_object(k, dy);
            if landed.is_some() {
                self.object_states[k].fall = None;
                ev.push(Event::Log(format!("t={:.2} object {} landed at height {:.0}", self.time, self.objects[k].name, self.object_matrix(k, false)[13])));
            }
        }
        self.falls_from = FallsFrom::Man;
    }
}
