//! Spent casings thrown out of a gun as it fires, drawn with the game's own shell model.
//!
//! The original's (`Shell`) leaves the man's right hand, turned as the hand, flies to the side of
//! his aim and is soon gone, through whatever is in its way. That is what shows to begin with.
//! The Enhanced one (`Casing`) leaves the gun's ejector, bounces on the level and lies a while: the
//! setting `casings`.
//! Each client makes its own casings from the shots it is told of.
//! They are for looks only. They are not sent and not kept in the sim.
//! A map unit is about a centimeter.

use crate::collision::CollisionWorld;
use crate::util::next_rng;
use crate::weapon::Weapon;

type V3 = [f32; 3];
/// Column-major, as OpenGL keeps it
pub type Mat4 = [f32; 16];

pub const GRAVITY: f32 = 980.0;
/// How far the center stays from a surface
const RADIUS: f32 = 0.6;
const BOUNCINESS: f32 = 0.35;
const GRIP: f32 = 0.7;
const SETTLES_BELOW: f32 = 40.0;
const MOST_BOUNCES: u32 = 3;
/// Slowdown on the floor, per second
const FRICTION: f32 = 12.0;
pub const REST_SECONDS: f32 = 8.0;
pub const FADE_SECONDS: f32 = 1.0;
/// Casings still flying after this long fell out of the level
const MOST_FLIGHT_SECONDS: f32 = 12.0;
pub const MOST: usize = 96;
/// Revolutions per second of the tumble in the air
const SPIN_RANGE: (f32, f32) = (15.0, 30.0);

fn add(a: V3, b: V3) -> V3 { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
fn sub(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
fn mul(a: V3, s: f32) -> V3 { [a[0] * s, a[1] * s, a[2] * s] }
fn dot(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn len(a: V3) -> f32 { dot(a, a).sqrt() }

pub fn apply(m: &Mat4, p: V3) -> V3 {
    add(apply_dir(m, p), [m[12], m[13], m[14]])
}

pub fn apply_dir(m: &Mat4, d: V3) -> V3 {
    [m[0] * d[0] + m[4] * d[1] + m[8] * d[2], m[1] * d[0] + m[5] * d[1] + m[9] * d[2], m[2] * d[0] + m[6] * d[1] + m[10] * d[2]]
}

/// `a` after `b`
pub fn mul_mat(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [0.0; 16];
    for c in 0..4 {
        for r in 0..4 {
            out[4 * c + r] = (0..4).map(|k| a[4 * k + r] * b[4 * c + k]).sum();
        }
    }
    out
}

pub fn invert_affine(m: &Mat4) -> Option<Mat4> {
    let a = |r: usize, c: usize| m[c * 4 + r];
    let cof = |r: usize, c: usize| {
        let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
        a(r1, c1) * a(r2, c2) - a(r1, c2) * a(r2, c1)
    };
    let det = a(0, 0) * cof(0, 0) + a(0, 1) * cof(0, 1) + a(0, 2) * cof(0, 2);
    if det.abs() < 1e-12 {
        return None;
    }
    let mut out = [0.0f32; 16];
    // The adjugate is the transposed cofactors. The inverse is adjugate / det.
    for r in 0..3 {
        for c in 0..3 {
            out[c * 4 + r] = cof(c, r) / det;
        }
    }
    let t = apply_dir(&out, [m[12], m[13], m[14]]);
    (out[12], out[13], out[14], out[15]) = (-t[0], -t[1], -t[2], 1.0);
    Some(out)
}

/// The original's: how many each man has, the next taking the oldest's place
pub const EACH: usize = 30;
/// Its speed, times a draw between these two, to the side of the aim and this much of it upward
const SPEED: f32 = 300.0;
const DRAW: (f32, f32) = (0.7, 1.0);
const UPWARD: f32 = 0.3;
/// The part of its speed it loses each second
const SLOWING: f32 = 0.5;
/// It is gone after so many seconds
const SHELL_SECONDS: f32 = 1.5;
/// or once it has travelled this much of the gun's height over the floor, looked for this far down
const WAY_PER_HEIGHT: f32 = 0.8;
const FLOOR_LOOK: f32 = 300.0;
/// and this far where there is no floor
const NO_FLOOR_LIMIT: f32 = 1000.0;

/// One of the original's casings in the air
#[derive(Clone, Debug)]
pub struct Shell {
    pub pos: V3,
    vel: V3,
    pub owner: usize,
    /// The hand's turn times the casing's size
    turn: [V3; 3],
    age: f32,
    way: f32,
    limit: f32,
}

impl Shell {
    /// Put in the `hand` (its place and turn in the map), thrown to the right of `aim`
    fn start(owner: usize, hand: &Mat4, size: f32, aim: V3, draw: f32, limit: f32) -> Shell {
        let turn = [0, 1, 2].map(|c| {
            let col = [hand[4 * c], hand[4 * c + 1], hand[4 * c + 2]];
            mul(col, size / len(col))
        });
        // Up across the aim: the map's right, shorter the steeper he aims
        let vel = mul([aim[2], UPWARD, -aim[0]], SPEED * draw);
        Shell { pos: [hand[12], hand[13], hand[14]], vel, owner, turn, age: 0.0, way: 0.0, limit }
    }

    pub fn velocity(&self) -> V3 {
        self.vel
    }

    /// False once it is gone
    fn fly(&mut self, dt: f32) -> bool {
        if self.age >= SHELL_SECONDS || self.way >= self.limit {
            return false;
        }
        self.vel = add(self.vel, mul(sub([0.0, -GRAVITY, 0.0], mul(self.vel, SLOWING)), dt));
        let step = mul(self.vel, dt);
        self.pos = add(self.pos, step);
        self.age += dt;
        self.way += len(step);
        true
    }

    /// Takes the game's shell model to the map: its own points, turned as the hand was
    pub fn model_matrix(&self) -> Mat4 {
        let [x, y, z] = self.turn;
        let t = self.pos;
        [x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, t[0], t[1], t[2], 1.0]
    }
}

/// Where a weapon throws its casings from, in its model's space (forward -Y, up +Z).
/// The port's x is how far out to the gun's right it sits.
/// Which way the right is depends on how the gun is drawn (see `Casings::eject`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ejector {
    pub port: V3,
    pub length: f32,
    /// A shotgun throws no bouncing casing as it fires, and the original's at its full size
    pub shotgun: bool,
}

impl Ejector {
    /// None for a weapon that has no case to throw (a launcher).
    /// The port sits back from the muzzle by an amount that depends on the weapon class.
    pub fn of(w: &Weapon) -> Option<Ejector> {
        // A shotgun has no shell sound of its own, and throws the original's all the same
        let shotgun = w.reload_class == "shotgun";
        if w.shell_sound.is_none() && !shotgun {
            return None;
        }
        let (back, length) = match w.class.as_str() {
            "pistol" | "machine pistol" => (7.0, 2.0),
            "long arm" | "sniper" => (42.0, 4.5),
            "compact" => (12.0, 2.0),
            _ => (20.0, 2.0),
        };
        Some(Ejector { port: [w.muzzle[0] + 1.5, w.muzzle[1] + back, w.muzzle[2] + 1.0], length, shotgun })
    }

    /// The size the original's casing has
    pub fn size(&self) -> f32 {
        if self.shotgun { 1.0 } else { 0.5 }
    }
}

#[derive(Clone, Debug)]
pub struct Casing {
    pub pos: V3,
    vel: V3,
    /// Degrees about the vertical, then end over end
    pub yaw: f32,
    pub pitch: f32,
    /// Degrees per second
    spin: f32,
    pub length: f32,
    /// The middle's height over the floor at rest: half the model's thickness at this size
    rest: f32,
    pub owner: usize,
    bounces: u32,
    resting: bool,
    /// Seconds in flight, restarted once it comes to rest
    since: f32,
}

impl Casing {
    /// The middle's height over the floor once it lies still
    pub fn rest(&self) -> f32 {
        self.rest
    }

    pub fn is_resting(&self) -> bool {
        self.resting
    }

    pub fn scale(&self) -> f32 {
        if self.resting { (1.0 - (self.since - REST_SECONDS) / FADE_SECONDS).clamp(0.0, 1.0) } else { 1.0 }
    }

    pub fn done(&self) -> bool {
        if self.resting { self.since >= REST_SECONDS + FADE_SECONDS } else { self.since >= MOST_FLIGHT_SECONDS }
    }

    // Width, thickness and length directions in map space
    fn axes(&self) -> [V3; 3] {
        let (sp, cp) = self.pitch.to_radians().sin_cos();
        let (sy, cy) = self.yaw.to_radians().sin_cos();
        let turn = |v: V3| {
            let v = [v[0], v[1] * cp - v[2] * sp, v[1] * sp + v[2] * cp];
            [v[0] * cy + v[2] * sy, v[1], -v[0] * sy + v[2] * cy]
        };
        [turn([1.0, 0.0, 0.0]), turn([0.0, 1.0, 0.0]), turn([0.0, 0.0, 1.0])]
    }

    fn touch(&mut self, normal: V3, h: f32) {
        let into = -dot(self.vel, normal);
        let floor = normal[1] > 0.7;
        if into <= 0.0 {
            return;
        }
        let along = add(self.vel, mul(normal, into));
        if floor && (self.bounces >= MOST_BOUNCES || into < SETTLES_BELOW) {
            self.vel = mul(along, (-FRICTION * h).exp());
            self.spin = 0.0;
            if len(self.vel) < 8.0 {
                self.vel = [0.0; 3];
                self.pos = sub(self.pos, mul(normal, RADIUS - self.rest));
                self.resting = true;
                self.since = 0.0;
            }
        } else {
            self.vel = add(mul(along, GRIP), mul(normal, into * BOUNCINESS));
            self.spin *= 0.5;
            self.bounces += 1;
        }
    }

    /// Takes the game's shell model to map space: its long side along the casing's length, its
    /// middle at the casing's place, and its size so the long side is the casing's length (ours:
    /// a pistol's casing is shorter than a rifle's), shrunk with the fade.
    pub fn model_matrix(&self, shape: &ShellShape) -> Mat4 {
        let [across, _, along] = self.axes();
        let up = self.axes()[1];
        let s = self.length * self.scale() / shape.length;
        // The model's x goes across, its y (the long side) along, its z up
        let cols = [mul(across, s), mul(along, s), mul(up, s)];
        let c = shape.center;
        let t = sub(self.pos, add(add(mul(cols[0], c[0]), mul(cols[1], c[1])), mul(cols[2], c[2])));
        [
            cols[0][0], cols[0][1], cols[0][2], 0.0,
            cols[1][0], cols[1][1], cols[1][2], 0.0,
            cols[2][0], cols[2][1], cols[2][2], 0.0,
            t[0], t[1], t[2], 1.0,
        ]
    }
}

/// The game's casing model, in data/model
pub const SHELL_MODEL: &str = "shell.qob";

/// How big the game's shell model is, in its own units
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShellShape {
    /// The middle of the model's box
    pub center: V3,
    /// The long side (the model's y)
    pub length: f32,
    /// The larger of the other two sides
    pub width: f32,
    /// The model's z side, which points up as it lies
    pub thickness: f32,
}

impl ShellShape {
    /// Measured from the model's vertices; none when it has no geometry
    pub fn of(model: &crate::map::Model) -> Option<ShellShape> {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for v in model.geometries.objects.iter().flat_map(|o| &o.vertices) {
            for (a, x) in [v.x, v.y, v.z].into_iter().enumerate() {
                lo[a] = lo[a].min(x);
                hi[a] = hi[a].max(x);
            }
        }
        if lo[1] > hi[1] || hi[1] - lo[1] <= 0.0 {
            return None;
        }
        Some(ShellShape { center: [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0], length: hi[1] - lo[1], width: (hi[0] - lo[0]).max(hi[2] - lo[2]), thickness: hi[2] - lo[2] })
    }
}

/// The shape of the game's shell model, read from the loaded game data (mods over data/)
pub fn load_shape() -> Option<ShellShape> {
    let model = crate::map::read_model(&std::path::Path::new("data/model").join(SHELL_MODEL)).ok()?;
    ShellShape::of(&model)
}

pub struct Casings {
    none: bool,
    list: Vec<Casing>,
    shells: Vec<Shell>,
    rng: u64,
    // The original's draws are apart, so that the bouncing ones fly the same whatever else is thrown
    shell_rng: u64,
    rest_per_length: f32,
}

impl Default for Casings {
    fn default() -> Self {
        // How thick the game's model lies, per unit of its length: half of that is the middle's height
        // over the floor at rest. Without the model, the old box's ratio.
        let rest_per_length = load_shape().map_or(0.25, |s| s.thickness / s.length / 2.0);
        Casings { none: false, list: Vec::new(), shells: Vec::new(), rng: 0x9E37_79B9_7F4A_7C15, shell_rng: 0x2545_F491_4F6C_DD1D, rest_per_length }
    }
}

impl Casings {
    pub fn iter(&self) -> impl Iterator<Item = &Casing> {
        self.list.iter()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty() && self.shells.is_empty()
    }

    pub fn shells(&self) -> impl Iterator<Item = &Shell> {
        self.shells.iter()
    }

    /// One of the original's for a shot of `owner`: in his `hand` (its place and turn in the map),
    /// to the side of `aim` (a unit vector), of `size`. How far it may travel goes by `gun`'s
    /// height over the floor.
    #[allow(clippy::too_many_arguments)]
    pub fn throw(&mut self, owner: usize, hand: &Mat4, size: f32, aim: V3, gun: V3, world: &CollisionWorld) {
        if self.none {
            return;
        }
        let draw = DRAW.0 + (next_rng(&mut self.shell_rng) >> 40) as f32 / (1u64 << 24) as f32 * (DRAW.1 - DRAW.0);
        let limit = world.grenade_hit(gun, [0.0, -1.0, 0.0], FLOOR_LOOK).map_or(NO_FLOOR_LIMIT, |hit| WAY_PER_HEIGHT * hit.dist);
        // The gun's height now is how far all of his may travel
        let mut his = 0;
        for s in self.shells.iter_mut().filter(|s| s.owner == owner) {
            s.limit = limit;
            his += 1;
        }
        if his >= EACH {
            if let Some(oldest) = self.shells.iter().position(|s| s.owner == owner) {
                self.shells.remove(oldest);
            }
        }
        self.shells.push(Shell::start(owner, hand, size, aim, draw, limit));
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// No casings are thrown at all (DETAIL LEVEL low)
    pub fn set_none(&mut self, none: bool) {
        self.none = none;
    }

    pub fn clear(&mut self) {
        self.list.clear();
        self.shells.clear();
    }

    fn between(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (next_rng(&mut self.rng) >> 40) as f32 / (1u64 << 24) as f32 * (hi - lo)
    }

    /// `gun` takes weapon space to view space and `to_world` takes view space to map space.
    /// The held gun is drawn in a narrower view than the world.
    /// Its offsets from the view's middle are `widen` times wider in the world's view.
    /// Any other gun uses 1.
    pub fn eject(&mut self, gun: &Mat4, to_world: &Mat4, ejector: &Ejector, owner: usize, widen: f32) {
        if self.none || ejector.shotgun {
            return;
        }
        // The models are made for a left-handed world.
        // A flipped gun (as a character holds it) has its right at +X.
        // An unflipped gun (as the held gun is) has its right at -X.
        let det = gun[0] * (gun[5] * gun[10] - gun[9] * gun[6]) - gun[4] * (gun[1] * gun[10] - gun[9] * gun[2]) + gun[8] * (gun[1] * gun[6] - gun[5] * gun[2]);
        let right = if det < 0.0 { 1.0 } else { -1.0 };
        let mut p = apply(gun, [right * ejector.port[0], ejector.port[1], ejector.port[2]]);
        p[0] *= widen;
        p[1] *= widen;
        let pos = apply(to_world, p);
        // Out to the right, up and a little back, with some spread
        let faster = self.between(0.8, 1.2);
        let out = [right * self.between(180.0, 260.0), self.between(30.0, 70.0), self.between(100.0, 170.0)];
        let mut v = mul(out, faster);
        let wobble = len(v) * 0.1;
        for a in &mut v {
            *a += self.between(-wobble, wobble);
        }
        let vel = apply_dir(to_world, apply_dir(gun, v));
        let turns = self.between(SPIN_RANGE.0, SPIN_RANGE.1) * if self.between(0.0, 1.0) < 0.5 { -360.0 } else { 360.0 };
        let (yaw, pitch) = (self.between(0.0, 360.0), self.between(0.0, 360.0));
        if self.list.len() >= MOST {
            self.list.remove(0);
        }
        self.list.push(Casing { pos, vel, yaw, pitch, spin: turns, length: ejector.length, rest: ejector.length * self.rest_per_length, owner, bounces: 0, resting: false, since: 0.0 });
    }

    pub fn update(&mut self, dt: f32, world: &CollisionWorld) {
        self.shells.retain_mut(|s| s.fly(dt));
        for c in &mut self.list {
            c.since += dt;
            if c.resting {
                // Settle flat, whichever way up it landed
                let goal = (c.pitch / 180.0).round() * 180.0;
                c.pitch += (goal - c.pitch) * (1.0 - (-30.0 * dt).exp());
                continue;
            }
            c.pitch += c.spin * dt;
            let mut left = dt;
            while left > 0.0 && !c.resting {
                // Small steps, so it cannot pass through a thin floor
                let h = left.min(1.0 / 120.0);
                left -= h;
                c.vel[1] -= GRAVITY * h;
                let step = mul(c.vel, h);
                let travel = len(step);
                if travel < 1e-4 {
                    continue;
                }
                let dir = mul(step, 1.0 / travel);
                match world.grenade_hit(c.pos, dir, travel + RADIUS) {
                    Some(hit) => {
                        c.pos = add(c.pos, mul(dir, (hit.dist - RADIUS).clamp(0.0, travel)));
                        c.touch(hit.normal, h);
                    }
                    None => {
                        c.pos = add(c.pos, step);
                        // A step along the floor can graze it without a hit. Stay above it.
                        if let Some(hit) = world.grenade_hit(c.pos, [0.0, -1.0, 0.0], RADIUS) {
                            c.pos[1] += (RADIUS - hit.dist) * hit.normal[1].abs();
                            c.touch(hit.normal, h);
                        }
                    }
                }
            }
        }
        self.list.retain(|c| !c.done());
    }
}

/// Where the muzzle of a gun drawn by `gun` (weapon space to view space) is in the map, and which way its barrel
/// points (a gun's model points along its own -Y). `widen` as in `Casings::eject`.
pub fn muzzle(gun: &Mat4, to_world: &Mat4, muzzle: [f32; 3], widen: f32) -> ([f32; 3], [f32; 3]) {
    let mut p = apply(gun, muzzle);
    p[0] *= widen;
    p[1] *= widen;
    let way = apply_dir(to_world, apply_dir(gun, [0.0, -1.0, 0.0]));
    (apply(to_world, p), mul(way, 1.0 / len(way)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gun_at(height: f32) -> Mat4 {
        let mut m = [0.0; 16];
        (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
        m[13] = height;
        m
    }

    // Weapon space is forward -Y, up +Z. Map space is Y up.
    // This turns one into the other with no flip, so the gun's right is -X.
    fn weapon_to_map() -> Mat4 {
        // (x, y, z) in the weapon -> (x, z, -y) in the map
        let mut m = [0.0; 16];
        (m[0], m[6], m[9], m[15]) = (1.0, -1.0, 1.0, 1.0);
        m
    }

    fn ejector() -> Ejector {
        Ejector { port: [1.5, -31.0, 14.0], length: 2.0, shotgun: false }
    }

    fn identity() -> Mat4 {
        gun_at(0.0)
    }

    fn fired(rounds: usize) -> Casings {
        let mut c = Casings::default();
        let gun = weapon_to_map();
        for _ in 0..rounds {
            let mut g = gun;
            g[13] = 150.0;
            c.eject(&g, &identity(), &ejector(), 0, 1.0);
        }
        c
    }

    fn run(c: &mut Casings, world: &CollisionWorld, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            c.update(1.0 / 60.0, world);
        }
    }

    #[test]
    fn the_inverse_undoes_the_matrix() {
        let mut m = [0.0; 16];
        let (s, c) = 30f32.to_radians().sin_cos();
        (m[0], m[2], m[8], m[10], m[15]) = (c, -s, s, -c, 1.0);
        m[5] = 1.0;
        (m[12], m[13], m[14]) = (100.0, -20.0, 7.0);
        let inv = invert_affine(&m).unwrap();
        let p = [3.0, 4.0, 5.0];
        let back = apply(&inv, apply(&m, p));
        for k in 0..3 {
            assert!((back[k] - p[k]).abs() < 1e-3, "{back:?}");
        }
    }

    #[test]
    fn a_casing_arcs_lands_bounces_and_comes_to_rest_to_the_right() {
        let world = CollisionWorld::flat_floor(0.0, 5000.0);
        let mut c = fired(1);
        let start = c.iter().next().unwrap().pos;
        assert!((start[1] - 164.0).abs() < 0.1 && (start[0] + 1.5).abs() < 0.1, "{start:?}");
        run(&mut c, &world, 0.05);
        assert!(c.iter().next().unwrap().pos[1] > start[1], "{:?}", c.iter().next().unwrap().pos);
        run(&mut c, &world, 2.0);
        let casing = c.iter().next().unwrap();
        assert!(casing.is_resting(), "{:?}", casing.pos);
        assert!((casing.pos[1] - casing.rest()).abs() < 0.2, "{:?}", casing.pos);
        assert!(casing.pos[0] < -20.0, "{:?}", casing.pos);
    }

    #[test]
    fn a_flipped_gun_throws_to_the_other_side() {
        let world = CollisionWorld::flat_floor(0.0, 5000.0);
        let mut c = Casings::default();
        let mut gun = [0.0; 16];
        (gun[0], gun[6], gun[9], gun[15]) = (1.0, 1.0, 1.0, 1.0);
        gun[13] = 150.0;
        c.eject(&gun, &identity(), &ejector(), 0, 1.0);
        assert!((c.iter().next().unwrap().pos[0] - 1.5).abs() < 0.1);
        run(&mut c, &world, 2.5);
        assert!(c.iter().next().unwrap().pos[0] > 20.0);
    }

    #[test]
    fn it_bounces_a_few_times_before_it_settles() {
        let world = CollisionWorld::flat_floor(0.0, 5000.0);
        let mut c = fired(1);
        let mut peaks = 0;
        let mut was_rising = false;
        let mut last = c.iter().next().unwrap().pos[1];
        for _ in 0..90 {
            c.update(1.0 / 60.0, &world);
            let y = c.iter().next().unwrap().pos[1];
            if was_rising && y < last {
                peaks += 1;
            }
            was_rising = y > last;
            last = y;
        }
        // The throw's peak, then at least one bounce
        assert!(peaks >= 2, "{peaks}");
    }

    #[test]
    fn with_none_set_no_casing_is_thrown() {
        let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        let mut c = Casings::default();
        c.set_none(true);
        c.eject(&identity, &identity, &Ejector { port: [0.0; 3], length: 1.0, shotgun: false }, 0, 1.0);
        assert!(c.is_empty());
        c.set_none(false);
        c.eject(&identity, &identity, &Ejector { port: [0.0; 3], length: 1.0, shotgun: false }, 0, 1.0);
        assert_eq!(c.len(), 1);
    }

    #[test]
    fn the_oldest_is_recycled_at_the_cap() {
        let mut c = Casings::default();
        let gun = gun_at(100.0);
        for owner in 0..MOST + 5 {
            c.eject(&gun, &identity(), &ejector(), owner, 1.0);
        }
        assert_eq!(c.len(), MOST);
        assert_eq!(c.iter().next().unwrap().owner, 5);
        assert_eq!(c.iter().last().unwrap().owner, MOST + 4);
    }

    #[test]
    fn it_shrinks_after_its_rest_and_is_gone_after_the_fade() {
        let world = CollisionWorld::flat_floor(0.0, 5000.0);
        let mut c = fired(1);
        while !c.iter().next().unwrap().is_resting() {
            c.update(1.0 / 60.0, &world);
        }
        run(&mut c, &world, REST_SECONDS - 0.2);
        assert_eq!(c.iter().next().unwrap().scale(), 1.0);
        run(&mut c, &world, 0.5);
        let s = c.iter().next().unwrap().scale();
        assert!(s < 1.0 && s > 0.0, "{s}");
        run(&mut c, &world, FADE_SECONDS + 0.2);
        assert!(c.is_empty());
    }

    #[test]
    fn casing_uses_shell_qob() {
        assert_eq!(SHELL_MODEL, "shell.qob");
        // The tests that need the game's files skip without them
        let Some(shape) = load_shape() else { return };
        // The shape is measured from the game's own model: a prism 8 long and under 3 across
        assert!((shape.length - 8.0).abs() < 0.01, "{shape:?}");
        assert!(shape.width > 2.0 && shape.width < 3.0, "{shape:?}");
        // The matrix puts the model's two ends the casing's length apart, about its middle
        let c = fired(1);
        let casing = c.iter().next().unwrap();
        let m = casing.model_matrix(&shape);
        let end = |s: f32| apply(&m, [shape.center[0], shape.center[1] + s * shape.length / 2.0, shape.center[2]]);
        let (a, b) = (end(-1.0), end(1.0));
        assert!((len(sub(a, b)) - casing.length).abs() < 1e-3, "{a:?} {b:?}");
        let mid = mul(add(a, b), 0.5);
        assert!(len(sub(mid, casing.pos)) < 1e-3, "{mid:?} {:?}", casing.pos);
    }

    #[test]
    fn a_resting_casing_lies_flat() {
        let Some(shape) = load_shape() else { return };
        let world = CollisionWorld::flat_floor(0.0, 5000.0);
        let mut c = fired(1);
        run(&mut c, &world, 3.0);
        let casing = c.iter().next().unwrap();
        let m = casing.model_matrix(&shape);
        // The model's box lies on the floor: its lowest corners touch it, none is under it, and
        // its top is the model's thickness (at this size) over it
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for y in [-1.0, 1.0] {
            for x in [-1.0, 1.0] {
                for z in [-1.0, 1.0] {
                    let p = apply(&m, [shape.center[0] + x * shape.width / 2.0, shape.center[1] + y * shape.length / 2.0, shape.center[2] + z * shape.thickness / 2.0]);
                    low = low.min(p[1]);
                    high = high.max(p[1]);
                }
            }
        }
        assert!(low.abs() < 0.03, "lowest corner {low}");
        assert!((high - 2.0 * casing.rest()).abs() < 0.03, "top {high}, rest {}", casing.rest());
        assert!((casing.pos[1] - casing.rest()).abs() < 0.03, "{:?}", casing.pos);
    }

    #[test]
    fn the_model_matrix_shrinks_with_the_fade() {
        let shape = ShellShape { center: [0.0; 3], length: 8.0, width: 2.0, thickness: 2.0 };
        let world = CollisionWorld::flat_floor(0.0, 5000.0);
        let mut c = fired(1);
        while !c.iter().next().unwrap().is_resting() {
            c.update(1.0 / 60.0, &world);
        }
        run(&mut c, &world, REST_SECONDS + 0.5);
        let casing = c.iter().next().unwrap();
        let m = casing.model_matrix(&shape);
        let span = len(sub(apply(&m, [0.0, 4.0, 0.0]), apply(&m, [0.0, -4.0, 0.0])));
        assert!(span < casing.length && span > 0.0, "{span}");
    }

    /// A hand turned as the map, at `at`
    fn hand_at(at: V3) -> Mat4 {
        let mut m = identity();
        (m[12], m[13], m[14]) = (at[0], at[1], at[2]);
        m
    }

    // The man aims along the map's +Z, so his right is +X
    fn thrown(c: &mut Casings, owner: usize, size: f32, height: f32) {
        c.throw(owner, &hand_at([0.0, height, 0.0]), size, [0.0, 0.0, 1.0], [0.0, height, 0.0], &CollisionWorld::flat_floor(0.0, 5000.0));
    }

    #[test]
    fn the_originals_casing_leaves_to_the_side_of_the_aim_and_a_little_up_and_slows() {
        let world = CollisionWorld::flat_floor(-5000.0, 9000.0);
        let mut shell = Shell::start(0, &hand_at([0.0; 3]), 0.5, [0.0, 0.0, 1.0], 1.0, NO_FLOOR_LIMIT);
        assert_eq!(shell.velocity(), [300.0, 90.0, -0.0]);
        for _ in 0..30 {
            assert!(shell.fly(1.0 / 60.0));
        }
        let want = [132.7, -73.1, 0.0];
        for k in 0..3 {
            assert!((shell.pos[k] - want[k]).abs() < 5.0, "{:?}", shell.pos);
        }
        // The draw is between 0.7 and 1
        let mut c = Casings::default();
        for owner in 0..50 {
            c.throw(owner, &hand_at([0.0; 3]), 0.5, [0.0, 0.0, 1.0], [0.0; 3], &world);
        }
        for s in c.shells() {
            let v = s.velocity();
            assert!(v[0] >= 210.0 && v[0] <= 300.0 && (v[1] - 0.3 * v[0]).abs() < 1e-3, "{v:?}");
        }
    }

    #[test]
    fn the_originals_casing_is_gone_after_its_time_or_its_way() {
        // No floor within 300 under the gun: it lasts its 1.5 s
        let empty = CollisionWorld::flat_floor(-5000.0, 9000.0);
        let mut c = Casings::default();
        c.throw(0, &hand_at([0.0; 3]), 0.5, [0.0, 0.0, 1.0], [0.0; 3], &empty);
        run(&mut c, &empty, 1.45);
        assert_eq!(c.shells().count(), 1);
        run(&mut c, &empty, 0.1);
        assert_eq!(c.shells().count(), 0);
        // 100 over the floor: gone once it has travelled 80
        let floor = CollisionWorld::flat_floor(0.0, 5000.0);
        let mut c = Casings::default();
        thrown(&mut c, 0, 0.5, 100.0);
        let start = [0.0, 100.0, 0.0];
        let (mut way, mut last) = (0.0, start);
        loop {
            let Some(pos) = c.shells().next().map(|s| s.pos) else { break };
            way += len(sub(pos, last));
            last = pos;
            assert!(way < 90.0, "{way}");
            c.update(1.0 / 60.0, &floor);
        }
        assert!(way > 75.0, "{way}");
    }

    #[test]
    fn a_man_has_thirty_and_the_next_takes_the_oldests_place() {
        let mut c = Casings::default();
        for i in 0..31 {
            c.throw(0, &hand_at([i as f32, 100.0, 0.0]), 0.5, [0.0, 0.0, 1.0], [0.0, 100.0, 0.0], &CollisionWorld::flat_floor(0.0, 5000.0));
        }
        thrown(&mut c, 1, 1.0, 100.0);
        let mine: Vec<f32> = c.shells().filter(|s| s.owner == 0).map(|s| s.pos[0]).collect();
        assert_eq!((mine.len(), mine[0]), (30, 1.0));
        assert_eq!(c.shells().count(), 31);
        c.clear();
        assert!(c.is_empty());
    }

    #[test]
    fn the_originals_casing_is_the_model_turned_as_the_hand_at_its_size() {
        // A hand turned a quarter about the vertical, drawn at twice the size: the casing keeps its own
        let mut hand = [0.0; 16];
        (hand[2], hand[5], hand[8], hand[15]) = (-2.0, 2.0, 2.0, 1.0);
        let shell = Shell::start(0, &hand, 0.5, [0.0, 0.0, 1.0], 1.0, NO_FLOOR_LIMIT);
        let m = shell.model_matrix();
        assert_eq!(apply_dir(&m, [1.0, 0.0, 0.0]), [0.0, 0.0, -0.5]);
        assert_eq!(apply_dir(&m, [0.0, 1.0, 0.0]), [0.0, 0.5, 0.0]);
    }

    #[test]
    fn none_of_the_originals_at_low_detail() {
        let mut c = Casings::default();
        c.set_none(true);
        thrown(&mut c, 0, 0.5, 100.0);
        assert!(c.is_empty());
    }

    #[test]
    fn a_shotgun_throws_no_bouncing_casing() {
        let mut c = Casings::default();
        c.eject(&weapon_to_map(), &identity(), &Ejector { shotgun: true, ..ejector() }, 0, 1.0);
        assert!(c.is_empty());
    }

    #[test]
    fn a_shotgun_throws_the_originals_casing_and_none_of_ours() {
        let Ok(mp5k) = crate::weapon::read(std::path::Path::new("data/kit/pw_mp5k.wpn")) else { return };
        let e = Ejector::of(&mp5k).unwrap();
        assert_eq!((e.port, e.size()), ([1.5, -31.0, 14.0], 0.5));
        let shotgun = crate::weapon::read(std::path::Path::new("data/kit/pw_shotgun.wpn")).unwrap();
        let e = Ejector::of(&shotgun).unwrap();
        assert_eq!((e.shotgun, e.size()), (true, 1.0));
    }

    #[test]
    fn the_muzzle_is_the_guns_own_point_and_the_barrel_its_minus_y() {
        let id = identity();
        assert_eq!(muzzle(&id, &id, [0.0, -43.0, 13.0], 1.0), ([0.0, -43.0, 13.0], [0.0, -1.0, 0.0]));
        assert_eq!(muzzle(&id, &id, [2.0, -43.0, 13.0], 2.0), ([4.0, -86.0, 13.0], [0.0, -1.0, 0.0]));
    }
}
