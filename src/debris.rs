//! The pieces a destroyed door throws: how they start, fly, bounce and come to rest. What they
//! strike is the sim's to find.

use crate::door::{Breaking, Door};

type V3 = [f32; 3];

/// How many pieces a door throws at each DETAIL LEVEL (low, medium, high)
pub const COUNTS: [u8; 3] = [2, 4, 5];
/// How far from the leaf's middle a piece starts, along each of the leaf's own axes
const SPREAD: f32 = 5.0;
/// A piece's speed for each point of the blast's damage
const SPEED: (f32, f32) = (11.7, 22.7);
/// How fast a piece turns, in radians a second
const SPIN: f32 = 1.57;
const GRAVITY: f32 = 980.0;
/// The share of its speed a second the air takes
const DRAG: f32 = 0.5;
/// The share of its speed a piece keeps at a contact
const KEPT: f32 = 0.617;
/// Below this after a contact it stops dead
const STOP_SPEED: f32 = 80.0;
/// Below this after a contact it turns no more
const SPIN_STOP_SPEED: f32 = 10.0;
/// The most the bounce is turned off the mirrored way, as the tangent of the angle
const CONE: f32 = 0.5236;
/// How long a piece may fly
pub const LIFE: f32 = 20.0;

/// One piece
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// Its model's file in `data/model`
    pub model: String,
    /// The record names no file for it: it flies and is never seen
    pub hidden: bool,
    pub pos: V3,
    pub vel: V3,
    pub scale: f32,
    /// Its local axes in the world
    pub turn: [V3; 3],
    /// What it turns about, and how fast
    pub axis: V3,
    pub spin: f32,
    /// It lay against something on the tick before
    pub touching: bool,
    /// Come to rest: it stays where it is
    pub rest: bool,
    pub age: f32,
    rng: u64,
}

fn add(a: V3, b: V3) -> V3 { std::array::from_fn(|i| a[i] + b[i]) }
fn sub(a: V3, b: V3) -> V3 { std::array::from_fn(|i| a[i] - b[i]) }
fn mul(a: V3, s: f32) -> V3 { a.map(|x| x * s) }
fn dot(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn cross(a: V3, b: V3) -> V3 { [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]] }
fn len(a: V3) -> f32 { dot(a, a).sqrt() }
fn unit(a: V3) -> V3 {
    let l = len(a);
    if l > 1e-6 { mul(a, 1.0 / l) } else { [0.0, 1.0, 0.0] }
}
fn mirrored(v: V3, n: V3) -> V3 { sub(v, mul(n, 2.0 * dot(v, n))) }
/// `v` turned `angle` radians about the unit `axis`
fn turned(v: V3, axis: V3, angle: f32) -> V3 {
    let (s, c) = angle.sin_cos();
    add(add(mul(v, c), mul(cross(axis, v), s)), mul(axis, dot(axis, v) * (1.0 - c)))
}

/// A draw from 0 to 1
fn draw(rng: &mut u64) -> f32 {
    *rng = rng.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *rng;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 24) as f32
}

pub fn between(rng: &mut u64, lo: f32, hi: f32) -> f32 {
    lo + (hi - lo) * draw(rng)
}

/// The pieces `door`, standing `open` of the way, throws when a blast at `from` doing `damage`
/// destroys it, each starting near the leaf's middle (see `scattered`)
#[allow(clippy::too_many_arguments)]
pub fn thrown(brk: &Breaking, door: &Door, open: f32, from: V3, damage: u32, count: u8, seed: u64, in_room: impl Fn(V3) -> bool, has_model: impl Fn(&str) -> bool) -> Vec<Piece> {
    let start = |rng: &mut u64| {
        let local: V3 = std::array::from_fn(|i| door.center_local[i] + between(rng, -SPREAD, SPREAD));
        door.place(local, open)
    };
    scattered(&brk.debris, brk.scale, start, from, damage, count, seed, in_room, has_model)
}

/// `count` pieces flung from a thing destroyed by `damage` done at `from`: the `models` in order and over
/// again, each at a point `start` draws, of a size between `scales`. One whose start is in
/// no room (`in_room`) is left out, and its model kept for the next. A model with no file
/// (`has_model`) flies unseen.
#[allow(clippy::too_many_arguments)]
pub fn scattered(models: &[String], scales: (f32, f32), start: impl Fn(&mut u64) -> V3, from: V3, damage: u32, count: u8, seed: u64, in_room: impl Fn(V3) -> bool, has_model: impl Fn(&str) -> bool) -> Vec<Piece> {
    let mut out = Vec::new();
    if models.is_empty() {
        return out;
    }
    let mut rng = seed;
    let mut next = 0;
    for _ in 0..count {
        let pos = start(&mut rng);
        if !in_room(pos) {
            continue;
        }
        let model = &models[next % models.len()];
        next += 1;
        let scale = between(&mut rng, scales.0, scales.1);
        let axis = unit(sub(pos, from));
        let speed = between(&mut rng, SPEED.0, SPEED.1) * damage as f32;
        out.push(Piece {
            model: model.clone(),
            hidden: !has_model(model),
            pos,
            vel: mul(axis, speed),
            scale,
            turn: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            axis,
            spin: SPIN,
            touching: false,
            rest: false,
            age: 0.0,
            rng: (draw(&mut rng).to_bits() as u64) << 32 | out.len() as u64,
        });
    }
    out
}

impl Piece {
    /// `dt` seconds of flight through the air: where it would be, not yet moved there
    pub fn fly(&mut self, dt: f32) -> V3 {
        self.age += dt;
        self.vel = add(self.vel, mul(sub([0.0, -GRAVITY, 0.0], mul(self.vel, DRAG)), dt));
        let angle = self.spin * dt;
        if angle != 0.0 {
            self.turn = self.turn.map(|a| turned(a, self.axis, angle));
        }
        add(self.pos, mul(self.vel, dt))
    }

    /// Flown its time, fallen out of the level or (`in_room` false) out of every room
    pub fn lost(&self, in_room: bool) -> bool {
        !self.rest && (self.age >= LIFE || self.pos[1] < 0.0 || !in_room)
    }

    /// It meets a face at `point` with the unit `normal`, a floor or not
    pub fn contact(&mut self, point: V3, normal: V3, floor: bool) {
        self.touching = true;
        self.pos = add(point, normal);
        self.axis = unit(mirrored(self.axis, normal));
        self.vel = mul(self.vel, KEPT);
        if len(self.vel) < STOP_SPEED {
            self.vel = [0.0; 3];
        }
        let speed = len(self.vel);
        if speed > 0.0 {
            let way = unit(mirrored(self.vel, normal));
            let side = unit(cross(way, if way[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] }));
            let side = turned(side, way, draw(&mut self.rng) * std::f32::consts::TAU);
            self.vel = mul(unit(add(way, mul(side, CONE * draw(&mut self.rng)))), speed);
        }
        if speed < SPIN_STOP_SPEED {
            self.spin = 0.0;
        }
        if floor {
            // The short way round, so that its own up is along the floor's normal
            let up = self.turn[1];
            let about = cross(up, normal);
            if len(about) > 1e-6 {
                let angle = len(about).atan2(dot(up, normal));
                let about = unit(about);
                self.turn = self.turn.map(|a| turned(a, about, angle));
            }
            self.vel = [0.0; 3];
            self.spin = 0.0;
            self.rest = true;
        }
    }

    /// Whether it is drawn at DETAIL LEVEL `detail`: at low a piece vanishes as it comes to rest
    pub fn shown(&self, detail: usize) -> bool {
        !self.hidden && !(detail == 0 && self.rest)
    }

    /// The column-major matrix that draws its model where it is
    pub fn matrix(&self) -> [f32; 16] {
        let [x, y, z] = self.turn.map(|a| mul(a, self.scale));
        let p = self.pos;
        [x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, p[0], p[1], p[2], 1.0]
    }
}

#[cfg(test)]
mod shown_tests {
    use super::*;

    #[test]
    fn at_low_detail_a_piece_at_rest_is_gone() {
        let mut p = scattered(&["a.qob".to_string()], (1.0, 1.0), |_| [0.0; 3], [0.0, -1.0, 0.0], 10, 1, 3, |_| true, |_| true).remove(0);
        for detail in 0..3 {
            assert!(p.shown(detail), "in the air at {detail}");
        }
        p.rest = true;
        assert!(!p.shown(0));
        assert!(p.shown(1) && p.shown(2));
        p.hidden = true;
        assert!(!p.shown(2));
    }
}
