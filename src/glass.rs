//! Breakable glass panes.
//!
//! A MAP lists each pane twice: as a dynamic object (`Glass`, with the
//! transform that places it) and as a small quad in the geometry list under
//! the same name, in the object's own space. This module puts the quads in the
//! world and answers whether a ray hits one, and builds the falling shards for
//! a pane that has broken.

use crate::level::Level;
use crate::map::{self, DynamicObjectKind};

type V3 = [f32; 3];

#[derive(Clone, Copy, Debug)]
pub struct PaneTri {
    pub p: [V3; 3],
    pub uv: [[f32; 2]; 3],
}

#[derive(Clone, Debug)]
pub struct Pane {
    pub name: String,
    /// What glass it is, by its record (`Kind::of_record`)
    pub kind: Kind,
    /// The pane's object, as an index into the MAP's objects
    pub object: usize,
    /// Index into the MAP's materials
    pub material: usize,
    /// Fraction of light let through (the material's opacity)
    pub opacity: f32,
    /// One side of the pane: the MAP stores both, for a two-sided material
    pub tris: Vec<PaneTri>,
}

/// The kinds of glass a level's record names: what breaks it and what stops a bullet
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Standard,
    Safety,
    BulletResistant,
    HeavyBulletResistant,
}

impl Kind {
    /// The kind a glass record names: "safetyGlass", "bulletResistantGlass" or
    /// "heavyBulletResistantGlass", and plain glass for any other word ("standardGlass", ...)
    pub fn of_record(word: &str) -> Kind {
        match word {
            "safetyGlass" => Kind::Safety,
            "bulletResistantGlass" => Kind::BulletResistant,
            "heavyBulletResistantGlass" => Kind::HeavyBulletResistant,
            _ => Kind::Standard,
        }
    }

    /// What it takes from a bullet that goes through, before the ammunition's door number scales
    /// it (`door::pierces`): plain and safety glass nothing, bullet-resistant 650, heavy 850. These
    /// are the game's own numbers for the kinds, not the level's.
    pub fn resistance(self) -> f32 {
        match self {
            Kind::Standard | Kind::Safety => 0.0,
            Kind::BulletResistant => 650.0,
            Kind::HeavyBulletResistant => 850.0,
        }
    }

    /// Whether a bullet's strike breaks it: `damage` is the bullet's (`gfcm::Gunfire::thing_damage`)
    /// and `hits` the pane's count of strikes, each adding the damage's remainder by 3, plus 1,
    /// this one counted. Plain glass breaks from damage over 3 or a second count; safety glass
    /// once the count passes 30; bullet-resistant glass never from a bullet.
    pub fn bullet_breaks(self, damage: u32, hits: u32) -> bool {
        match self {
            Kind::Standard => damage > 3 || hits > 1,
            Kind::Safety => hits > 30,
            Kind::BulletResistant | Kind::HeavyBulletResistant => false,
        }
    }

    /// As `bullet_breaks`, for a blast's strike: plain glass as from a bullet, safety glass also
    /// from damage over 8, bullet-resistant glass from damage over 16, heavy from 25 up
    pub fn blast_breaks(self, damage: u32, hits: u32) -> bool {
        match self {
            Kind::Standard => damage > 3 || hits > 1,
            Kind::Safety => damage > 8 || hits > 30,
            Kind::BulletResistant => damage > 16,
            Kind::HeavyBulletResistant => damage >= 25,
        }
    }
}

/// What a strike of `damage` adds to a pane's count (`Kind::bullet_breaks`)
pub fn strike_count(damage: u32) -> u32 {
    damage % 3 + 1
}

impl Pane {
    pub fn center(&self) -> V3 {
        let mut c = [0.0; 3];
        let mut n: f32 = 0.0;
        for t in &self.tris {
            for p in t.p {
                for a in 0..3 {
                    c[a] += p[a];
                }
                n += 1.0;
            }
        }
        c.map(|v| v / n.max(1.0))
    }

    /// Distance along unit `dir` from `origin` to the pane, if the ray crosses it
    pub fn raycast(&self, origin: V3, dir: V3) -> Option<f32> {
        self.tris.iter()
            .filter_map(|t| crate::combat::ray_triangle(origin, dir, t.p[0], t.p[1], t.p[2]))
            .fold(None, |best: Option<f32>, d| Some(best.map_or(d, |b| b.min(d))))
    }

    /// Distance from `point` to the nearest corner or the center, for blast radius checks
    pub fn distance_to(&self, point: V3) -> f32 {
        let dist = |a: V3| ((a[0] - point[0]).powi(2) + (a[1] - point[1]).powi(2) + (a[2] - point[2]).powi(2)).sqrt();
        self.tris.iter().flat_map(|t| t.p).map(dist).chain([dist(self.center())]).fold(f32::MAX, f32::min)
    }
}

/// Every glass pane in the level, placed in the world
pub fn panes(level: &dyn Level) -> Vec<Pane> {
    level.panes()
}

/// The panes of a `.map`
pub(crate) fn read_panes(level: &map::Map) -> Vec<Pane> {
    let mut out = Vec::new();
    for d in &level.dynamic_objects.dynamic_objects {
        if !matches!(d.kind, DynamicObjectKind::Glass { .. }) {
            continue;
        }
        // The object with the very name. Whether the original compares the names without case is
        // not known; a record naming no object so is reported when the level is read (`Map::problems`)
        let objects = &level.geometries.objects;
        let Some(index) = objects.iter().position(|o| o.name == d.name) else { continue };
        let object = &objects[index];
        let tm = &d.tm;
        let place = |v: &map::Vertex| -> V3 {
            [
                tm.x_axis.x * v.x + tm.y_axis.x * v.y + tm.z_axis.x * v.z + tm.position.x,
                tm.x_axis.y * v.x + tm.y_axis.y * v.y + tm.z_axis.y * v.z + tm.position.y,
                tm.x_axis.z * v.x + tm.y_axis.z * v.y + tm.z_axis.z * v.z + tm.position.z,
            ]
        };
        let mut tris = Vec::new();
        let mut seen: Vec<[u16; 3]> = Vec::new();
        let mut material = 0;
        for od in &object.object_datas {
            material = od.material as usize;
            // Every face; one whose texture corners are missing is drawn with none (what is
            // missing is reported when the level is read, `Map::problems`)
            for (k, &(i0, i1, i2)) in od.faces.face_indices.iter().enumerate() {
                let mut key = [i0, i1, i2];
                key.sort_unstable();
                if seen.contains(&key) {
                    continue; // the back side of one already taken
                }
                seen.push(key);
                let (t0, t1, t2) = od.faces.texture_indices.get(k).copied().unwrap_or((u16::MAX, u16::MAX, u16::MAX));
                let (Some(a), Some(b), Some(c)) = (
                    object.vertices.get(i0 as usize),
                    object.vertices.get(i1 as usize),
                    object.vertices.get(i2 as usize),
                ) else { continue };
                let uv = |t: u16| od.texture_vertices.uv_coords.get(t as usize).map_or([0.0; 2], |u| [u.u, u.v]);
                tris.push(PaneTri { p: [place(a), place(b), place(c)], uv: [uv(t0), uv(t1), uv(t2)] });
            }
        }
        let opacity = level.materials.materials.get(material).map_or(1.0, |m| m.opacity);
        let kind = match &d.kind {
            DynamicObjectKind::Glass { name } => Kind::of_record(name),
            _ => Kind::Standard,
        };
        out.push(Pane { name: d.name.clone(), kind, object: index, material, opacity, tris });
    }
    out
}

// ---- Breaking ----------------------------------------------------------------

use crate::motion::{quat_mul, quat_rotate};

fn sub(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
fn add(a: V3, b: V3) -> V3 { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
fn mul(a: V3, s: f32) -> V3 { [a[0] * s, a[1] * s, a[2] * s] }
fn dot(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 1e-9 { mul(a, 1.0 / l) } else { [0.0, 1.0, 0.0] }
}

/// A pane as a rectangle: `origin + x * u + y * v`, with unit, perpendicular
/// `u` and `v`, for `x` in `0..width` and `y` in `0..height` (map units)
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub origin: V3,
    pub u: V3,
    pub v: V3,
    pub width: f32,
    pub height: f32,
}

impl Pane {
    /// The pane's rectangle, found from its corners
    pub fn rect(&self) -> Rect {
        let mut pts: Vec<V3> = Vec::new();
        for t in &self.tris {
            for p in t.p {
                if !pts.iter().any(|q| dot(sub(*q, p), sub(*q, p)) < 1e-2) {
                    pts.push(p);
                }
            }
        }
        // From one corner, the two nearest others are its neighbors
        let o = pts[0];
        let mut others: Vec<V3> = pts[1..].to_vec();
        others.sort_by(|a, b| dot(sub(*a, o), sub(*a, o)).total_cmp(&dot(sub(*b, o), sub(*b, o))));
        let (a, b) = (sub(others[0], o), sub(others[1], o));
        let (width, height) = (dot(a, a).sqrt(), dot(b, b).sqrt());
        Rect { origin: o, u: norm(a), v: norm(b), width, height }
    }
}

// ---- The cut: the crack on a whole pane, the pieces of a broken one --------------------------

/// What struck a pane, for the view: a bullet, a blast, or a thing thrown or flung. A blast cuts
/// round the pane's middle and pushes the pieces away from itself; the others cut round where they
/// struck, and their pieces drop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strike {
    Bullet,
    Blast,
    Thrown,
}

/// The least damage number that breaks plain glass at once: what a break with no number to go
/// by has
pub const LEAST_BREAKING: u32 = 4;

/// One piece of a cut pane: a triangle of the pane's texture in a grey of its own. The difference
/// in grey from piece to piece is the whole visible crack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub p: [V3; 3],
    pub uv: [[f32; 2]; 3],
    /// What the texture is multiplied by, 113 to 148 of 255
    pub grey: f32,
}

/// The greys a piece is picked between
const GREY: (f32, f32) = (0.4431, 0.5804);
/// A pane of this area or more is cut finer
const LARGE_PANE: f32 = 20000.0;
/// Where along its length an edge of the outline is split
const SPLIT: (f32, f32) = (0.25, 0.75);

/// A number from 0 to 1 at each call, the same run of them from the same seed
fn randoms(seed: u64) -> impl FnMut() -> f32 {
    let mut s = (seed ^ 0x9E37_79B9_7F4A_7C15).wrapping_mul(0xBF58_476D_1CE4_E5B9) | 1;
    move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 40) as f32 / (1u64 << 24) as f32
    }
}

fn length(a: V3) -> f32 { dot(a, a).sqrt() }

/// Where `p` lies in triangle `t`: the three corners' shares, and the smallest of them (below 0
/// outside it); none for a triangle of no area
fn shares(t: &PaneTri, p: V3) -> Option<([f32; 3], f32)> {
    let (v0, v1, v2) = (sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0]), sub(p, t.p[0]));
    let (d00, d01, d11) = (dot(v0, v0), dot(v0, v1), dot(v1, v1));
    let (d20, d21) = (dot(v2, v0), dot(v2, v1));
    let den = d00 * d11 - d01 * d01;
    if den.abs() < 1e-9 {
        return None;
    }
    let b1 = (d11 * d20 - d01 * d21) / den;
    let b2 = (d00 * d21 - d01 * d20) / den;
    let b = [1.0 - b1 - b2, b1, b2];
    Some((b, b[0].min(b1).min(b2)))
}

/// The face `p` lies in (else the one it is nearest to lying in), and where in it
fn face_at(faces: &[PaneTri], p: V3) -> (usize, [f32; 3]) {
    faces.iter().enumerate()
        .filter_map(|(i, t)| shares(t, p).map(|(b, worst)| (i, b, worst)))
        .max_by(|a, b| a.2.total_cmp(&b.2))
        .map_or((0, [1.0 / 3.0; 3]), |(i, b, _)| (i, b))
}

fn point_in(t: &PaneTri, b: [f32; 3]) -> V3 {
    add(add(mul(t.p[0], b[0]), mul(t.p[1], b[1])), mul(t.p[2], b[2]))
}

/// The middle of a pane's faces
fn middle(faces: &[PaneTri]) -> V3 {
    let sum = faces.iter().flat_map(|t| t.p).fold([0.0; 3], add);
    mul(sum, 1.0 / (faces.len() * 3).max(1) as f32)
}

/// A point of the outline with its texture coordinates
type Corner = (V3, [f32; 2]);

/// The edges of the faces that no other face shares: the pane's outline
fn outline(faces: &[PaneTri]) -> Vec<(Corner, Corner)> {
    let same = |a: V3, b: V3| length(sub(a, b)) < 0.1;
    let edges: Vec<(Corner, Corner)> = faces.iter()
        .flat_map(|t| (0..3).map(move |k| ((t.p[k], t.uv[k]), (t.p[(k + 1) % 3], t.uv[(k + 1) % 3]))))
        .collect();
    edges.iter()
        .filter(|(a, b)| edges.iter().filter(|(c, d)| (same(a.0, c.0) && same(b.0, d.0)) || (same(a.0, d.0) && same(b.0, c.0))).count() == 1)
        .copied()
        .collect()
}

/// The edge from `a` to `b` as `parts` runs (1, 2 or 4): the points after `a`, `b` the last
fn split_edge(a: Corner, b: Corner, parts: usize, rand: &mut impl FnMut() -> f32, out: &mut Vec<Corner>) {
    if parts < 2 {
        out.push(b);
        return;
    }
    let t = SPLIT.0 + rand() * (SPLIT.1 - SPLIT.0);
    let m = (add(a.0, mul(sub(b.0, a.0), t)), [0, 1].map(|k| a.1[k] + (b.1[k] - a.1[k]) * t));
    split_edge(a, m, parts / 2, rand, out);
    split_edge(m, b, parts / 2, rand, out);
}

/// Cut a pane round `centre`: every edge of its outline makes triangles with it, 1, 2 or 4 of them
/// by the DETAIL LEVEL (`detail`: 0 low, 1 medium, 2 high) and the pane's area
pub fn cut(faces: &[PaneTri], centre: V3, detail: usize, seed: u64) -> Vec<Piece> {
    // A face given again, as a pane's back face on corners of its own, would leave the outline with no edge
    let same = |a: V3, b: V3| length(sub(a, b)) < 0.1;
    let mut once: Vec<PaneTri> = Vec::new();
    for t in faces {
        if !once.iter().any(|o| t.p.iter().all(|&p| o.p.iter().any(|&q| same(p, q)))) {
            once.push(*t);
        }
    }
    let faces = &once[..];
    if faces.is_empty() {
        return Vec::new();
    }
    let mut rand = randoms(seed);
    let area: f32 = faces.iter().map(|t| length(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0]))) / 2.0).sum();
    let parts = match (detail, area >= LARGE_PANE) {
        (0, _) | (1, false) => 1,
        (1, true) | (_, false) => 2,
        (_, true) => 4,
    };
    let (face, b) = face_at(faces, centre);
    let uv = faces[face].uv;
    let at: Corner = (centre, [0, 1].map(|k| uv[0][k] * b[0] + uv[1][k] * b[1] + uv[2][k] * b[2]));
    let mut pieces = Vec::new();
    for (from, to) in outline(faces) {
        let mut points = vec![from];
        split_edge(from, to, parts, &mut rand, &mut points);
        for w in points.windows(2) {
            let grey = GREY.0 + rand() * (GREY.1 - GREY.0);
            // Struck on this edge, or on its line: nothing lies between
            let edge = sub(w[1].0, w[0].0);
            if length(cross(sub(at.0, w[0].0), edge)) <= 0.1 * length(edge) {
                continue;
            }
            pieces.push(Piece { p: [at.0, w[0].0, w[1].0], uv: [at.1, w[0].1, w[1].1], grey });
        }
    }
    pieces
}

/// A pane's cut as it is kept: the pieces its first strike cut, held in the pane's own frame, so that a pane a door
/// carries keeps them as it moves
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    centre: V3,
    pieces: Vec<Piece>,
}

/// The frame of a pane's first face with an area: a corner, two edges from it, and the face's normal
fn frame(faces: &[PaneTri]) -> Option<[V3; 4]> {
    faces.iter().find_map(|t| {
        let (u, v) = (sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0]));
        let n = cross(u, v);
        (length(n) > 0.0).then(|| [t.p[0], u, v, norm(n)])
    })
}

/// `p` as its shares of the frame's two edges and its distance off the face
fn into_frame([o, u, v, n]: [V3; 4], p: V3) -> V3 {
    let d = sub(p, o);
    let (uu, uv, vv, du, dv) = (dot(u, u), dot(u, v), dot(v, v), dot(d, u), dot(d, v));
    let den = uu * vv - uv * uv;
    [(vv * du - uv * dv) / den, (uu * dv - uv * du) / den, dot(d, n)]
}

fn out_of_frame([o, u, v, n]: [V3; 4], p: V3) -> V3 {
    add(o, add(add(mul(u, p[0]), mul(v, p[1])), mul(n, p[2])))
}

impl Cut {
    pub fn new(faces: &[PaneTri], at: V3, by: Strike, detail: usize, seed: u64) -> Cut {
        // A bullet cuts round where it struck; a blast, and a thing thrown or flung, round the middle
        let centre = match faces.get(face_at(faces, at).0) {
            Some(t) if by == Strike::Bullet => point_in(t, face_at(faces, at).1),
            _ => middle(faces),
        };
        let Some(frame) = frame(faces) else { return Cut { centre, pieces: Vec::new() } };
        let pieces = cut(faces, centre, detail, seed).into_iter().map(|p| Piece { p: p.p.map(|c| into_frame(frame, c)), ..p }).collect();
        Cut { centre: into_frame(frame, centre), pieces }
    }

    pub fn centre(&self, faces: &[PaneTri]) -> V3 {
        frame(faces).map_or(self.centre, |f| out_of_frame(f, self.centre))
    }

    /// The pieces where the pane's faces are now; none for a pane that could not be cut
    pub fn pieces(&self, faces: &[PaneTri]) -> Vec<Piece> {
        let Some(frame) = frame(faces) else { return Vec::new() };
        self.pieces.iter().map(|p| Piece { p: p.p.map(|c| out_of_frame(frame, c)), ..*p }).collect()
    }
}

/// The cracked panes of a scene, by pane: each cut once, at its first strike
#[derive(Clone, Debug, Default)]
pub struct Cracks(std::collections::BTreeMap<usize, Cut>);

impl Cracks {
    /// Cut the pane by `make`, unless it has its cut already
    pub fn strike_with(&mut self, pane: usize, make: impl FnOnce() -> Cut) {
        self.0.entry(pane).or_insert_with(make);
    }

    pub fn get(&self, pane: usize) -> Option<&Cut> {
        self.0.get(&pane)
    }

    /// The pane broke: its cut, if it had one, which it keeps no longer
    pub fn take(&mut self, pane: usize) -> Option<Cut> {
        self.0.remove(&pane)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Every pane whole again
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

// ---- Falling ---------------------------------------------------------------------------------

/// Gravity on a flying piece, map units per second squared
const GRAVITY: f32 = 980.0;
/// The share of its speed a flying or sliding piece loses each second
const DRAG: f32 = 0.5;
/// The fastest a piece sets off is this times the strike's damage number
const SPEED_PER_DAMAGE: f32 = 80.0;
/// How fast a blast's pieces turn, radians a second
const SPIN: (f32, f32) = (0.35, 1.57);
/// What a piece shrinks to at its first contact, and how far off the surface it is set
const SHRINK: f32 = 0.35;
const LIFT: f32 = 3.0;
/// A contact whose normal points up by this much or more is a floor
const FLOOR_UP: f32 = 0.7754;
/// The share of its speed a piece that came straight down slides off with
const SLIDE: f32 = 0.75;
/// A sliding piece stops below this speed
const SLIDE_STOP: f32 = 150.0;
/// Seconds a landed piece stays
const LANDED_SECONDS: f32 = 2.0;
/// Seconds a piece that lands nowhere stays
const AIR_SECONDS: f32 = 10.0;

/// One piece of a broken pane in flight or lying
#[derive(Clone, Debug)]
pub struct Shard {
    /// Corners round the middle of the piece
    from_middle: [V3; 3],
    pub uv: [[f32; 2]; 3],
    pub grey: f32,
    pub pos: V3,
    pub vel: V3,
    rot: [f32; 4],
    /// What it turns about, and how fast (radians a second)
    pub axis: V3,
    pub rate: f32,
    /// Seconds since it landed on a floor
    pub landed: Option<f32>,
    air: f32,
    /// It has touched something, and shrunk
    touched: bool,
    gone: bool,
}

impl Shard {
    /// The corners in the world
    pub fn corners(&self) -> [V3; 3] {
        self.from_middle.map(|l| add(self.pos, quat_rotate(self.rot, l)))
    }

    // Turn it so that it lies level
    fn lie_flat(&mut self) {
        let c = self.corners();
        let n = norm(cross(sub(c[1], c[0]), sub(c[2], c[0])));
        let up = [0.0, if n[1] >= 0.0 { 1.0 } else { -1.0 }, 0.0];
        let axis = cross(n, up);
        let q = [axis[0], axis[1], axis[2], 1.0 + dot(n, up)];
        let l = q.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
        self.rot = quat_mul(q.map(|x| x / l), self.rot);
    }
}

/// A pane that has broken: its pieces, falling
#[derive(Clone, Debug)]
pub struct Fracture {
    pub material: usize,
    pub opacity: f32,
    pub shards: Vec<Shard>,
    /// At low detail a piece is gone at its first contact
    low: bool,
    seed: u64,
}

impl Fracture {
    /// The `pieces` of a pane of `material` as they set off: from a blast at `point`, away from it
    /// and spinning; else straight down. `damage` is the strike's damage number.
    #[allow(clippy::too_many_arguments)]
    pub fn new(material: usize, opacity: f32, pieces: &[Piece], by: Strike, point: V3, damage: u32, low: bool, seed: u64) -> Fracture {
        let mut rand = randoms(seed);
        // A thing thrown or flung goes by the blast rules, with its own strength
        let (by, damage) = if by == Strike::Thrown { (Strike::Blast, crate::grenade::PANE_HIT) } else { (by, damage) };
        let shards = pieces.iter().map(|piece| {
            let pos = mul(piece.p.into_iter().fold([0.0; 3], add), 1.0 / 3.0);
            let speed = rand() * SPEED_PER_DAMAGE * damage as f32;
            let (vel, axis, rate) = if by == Strike::Blast {
                let away = norm(sub(pos, point));
                // Square to the way it goes and to up; straight up or down, it does not turn
                let axis = cross(away, [0.0, 1.0, 0.0]);
                let rate = SPIN.0 + rand() * (SPIN.1 - SPIN.0);
                if length(axis) < 1e-4 { (mul(away, speed), [0.0; 3], 0.0) } else { (mul(away, speed), norm(axis), rate) }
            } else {
                ([0.0, -speed, 0.0], [0.0; 3], 0.0)
            };
            Shard { from_middle: piece.p.map(|p| sub(p, pos)), uv: piece.uv, grey: piece.grey, pos, vel, rot: [0.0, 0.0, 0.0, 1.0], axis, rate, landed: None, air: 0.0, touched: false, gone: false }
        }).collect();
        Fracture { material, opacity, shards, low, seed }
    }

    /// Advance by `dt` seconds. `hit(from, to)` gives where the way between them first meets
    /// something solid, and the unit normal of what it meets.
    pub fn update(&mut self, dt: f32, hit: &dyn Fn(V3, V3) -> Option<(V3, V3)>) {
        let mut rand = randoms(self.seed);
        for s in &mut self.shards {
            // Its own direction to slide off in, whenever it comes to that
            let turn = rand() * std::f32::consts::TAU;
            if let Some(t) = &mut s.landed {
                *t += dt;
                if *t >= LANDED_SECONDS {
                    s.gone = true;
                    continue;
                }
                if s.vel == [0.0; 3] {
                    continue;
                }
                // Sliding: the drag alone, and gravity where there is no floor under it
                s.vel = mul(s.vel, 1.0 - DRAG * dt);
                if hit(s.pos, sub(s.pos, [0.0, LIFT + 1.0, 0.0])).is_none() {
                    s.vel[1] -= GRAVITY * dt;
                } else {
                    s.vel[1] = 0.0;
                    if length(s.vel) < SLIDE_STOP {
                        s.vel = [0.0; 3];
                    }
                }
                let next = add(s.pos, mul(s.vel, dt));
                match hit(s.pos, next) {
                    Some((point, n)) => {
                        s.pos = add(point, mul(n, LIFT));
                        s.vel = if n[1] >= FLOOR_UP { sub(s.vel, mul(n, dot(s.vel, n))) } else { sub(s.vel, mul(n, 2.0 * dot(s.vel, n))) };
                    }
                    None => s.pos = next,
                }
                continue;
            }
            s.air += dt;
            if s.air > AIR_SECONDS {
                s.gone = true;
                continue;
            }
            s.vel = sub(add(s.vel, [0.0, -GRAVITY * dt, 0.0]), mul(s.vel, DRAG * dt));
            let next = add(s.pos, mul(s.vel, dt));
            let Some((point, n)) = hit(s.pos, next) else {
                s.pos = next;
                if s.rate > 0.0 {
                    let (sin, cos) = (s.rate * dt / 2.0).sin_cos();
                    s.rot = quat_mul([s.axis[0] * sin, s.axis[1] * sin, s.axis[2] * sin, cos], s.rot);
                }
                continue;
            };
            if self.low {
                s.gone = true;
                continue;
            }
            if !s.touched {
                s.touched = true;
                s.from_middle = s.from_middle.map(|l| mul(l, SHRINK));
            }
            s.pos = add(point, mul(n, LIFT));
            if n[1] < FLOOR_UP {
                s.vel = sub(s.vel, mul(n, 2.0 * dot(s.vel, n)));
                continue;
            }
            let along = sub(s.vel, mul(n, dot(s.vel, n)));
            s.vel = if length(along) > 1e-3 { along } else { mul([turn.cos(), 0.0, turn.sin()], SLIDE * length(s.vel)) };
            if length(s.vel) < SLIDE_STOP {
                s.vel = [0.0; 3];
            }
            s.lie_flat();
            s.rate = 0.0;
            s.landed = Some(0.0);
        }
        self.shards.retain(|s| !s.gone);
    }

    pub fn done(&self) -> bool {
        self.shards.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn citystreet() -> Vec<Pane> {
        panes(&map::read(Path::new("data/map/m00/citystreet_large.map")).unwrap())
    }

    #[test]
    fn a_records_word_names_its_glass_and_what_breaks_it() {
        assert_eq!(Kind::of_record("safetyGlass"), Kind::Safety);
        assert_eq!(Kind::of_record("heavyBulletResistantGlass"), Kind::HeavyBulletResistant);
        assert_eq!(Kind::of_record("standardGlass"), Kind::Standard);
        assert_eq!(Kind::of_record("security glass"), Kind::Standard);
        assert!(Kind::Standard.bullet_breaks(4, 2) && Kind::Standard.bullet_breaks(0, 2) && !Kind::Standard.bullet_breaks(3, 1));
        assert!(!Kind::Safety.bullet_breaks(20, 30) && Kind::Safety.bullet_breaks(0, 31));
        assert!(!Kind::BulletResistant.bullet_breaks(38, 1000));
        assert_eq!((strike_count(0), strike_count(4), strike_count(5)), (1, 2, 3));
        assert!(Kind::Safety.blast_breaks(9, 1) && !Kind::Safety.blast_breaks(8, 3));
        assert!(Kind::BulletResistant.blast_breaks(17, 1) && !Kind::BulletResistant.blast_breaks(16, 99));
        assert!(Kind::HeavyBulletResistant.blast_breaks(25, 1) && !Kind::HeavyBulletResistant.blast_breaks(24, 99));
    }

    #[test]
    fn cl07s_panes_are_heavy_bullet_resistant() {
        let path = std::path::Path::new("data/map/cl07/cl07.map");
        if !path.exists() {
            return;
        }
        let level = crate::map::read(path).unwrap();
        let panes = panes(&level);
        assert!(panes.iter().any(|p| p.name == "02_glass01" && p.kind == Kind::HeavyBulletResistant), "{:?}", panes.iter().map(|p| (&p.name, p.kind)).collect::<Vec<_>>());
    }

    fn window() -> Pane {
        citystreet().into_iter().find(|p| p.name == "02_glass").unwrap()
    }

    // A pane's record names its object exactly: one that names it in other letters finds no
    // object, makes no pane, and is reported when the level is read; the object is then a wall,
    // as any other
    #[test]
    fn a_pane_whose_record_names_its_object_in_other_letters_is_reported_and_left_out() {
        let path = Path::new("data/map/m00/citystreet_large.map");
        if !path.exists() {
            eprintln!("SKIPPED: no game data");
            return;
        }
        let level = map::read(path).unwrap();
        let mut renamed = level.clone();
        let record = renamed.dynamic_objects.dynamic_objects.iter_mut().find(|d| d.name == "02_glass").unwrap();
        record.name = "02_GLASS".to_string();
        let found = panes(&renamed);
        assert_eq!(found.len(), 6);
        assert!(found.iter().all(|p| p.name != "02_GLASS"));
        // Each pane's own object, by its place in the level
        for p in &panes(&level) {
            assert_eq!(level.geometries.objects[p.object].name, p.name);
        }
        assert!(renamed.problems().iter().any(|p| p.contains("glass \"02_GLASS\" names no object")), "{:?}", renamed.problems());
    }

    #[test]
    fn citystreet_windows_are_placed_where_their_objects_are() {
        if !std::path::Path::new("data/map/m00/citystreet_large.map").exists() {
            eprintln!("SKIPPED: no game data");
            return;
        }
        let panes = citystreet();
        assert_eq!(panes.len(), 7);
        let w = window();
        assert_eq!(w.tris.len(), 2);
        let c = w.center();
        assert!((c[0] - 32267.0).abs() < 1.0 && (c[1] - 33467.0).abs() < 1.0 && (c[2] - 34727.0).abs() < 1.0, "{c:?}");
        // A ray straight at the pane's center hits it, one beside it misses
        let hit = w.raycast([c[0], c[1], c[2] + 500.0], [0.0, 0.0, -1.0]).unwrap();
        assert!((hit - 500.0).abs() < 1.0);
        assert!(w.raycast([c[0] + 1000.0, c[1], c[2] + 500.0], [0.0, 0.0, -1.0]).is_none());
    }

    #[test]
    fn the_rectangle_is_the_panes_size() {
        if !std::path::Path::new("data/map/m00/citystreet_large.map").exists() {
            eprintln!("SKIPPED: no game data");
            return;
        }
        let r = window().rect();
        let (a, b) = (r.width.min(r.height), r.width.max(r.height));
        assert!((a - 100.0).abs() < 0.1 && (b - 200.0).abs() < 0.1, "{a} x {b}");
        assert!(dot(r.u, r.v).abs() < 1e-3);
    }

    /// A pane `width` by `height` standing in the x/y plane, two faces, its texture once across it
    fn flat(width: f32, height: f32) -> Vec<PaneTri> {
        let at = |x: f32, y: f32| [x, y, 0.0];
        let uv = |x: f32, y: f32| [x / width, y / height];
        let tri = |c: [(f32, f32); 3]| PaneTri { p: c.map(|(x, y)| at(x, y)), uv: c.map(|(x, y)| uv(x, y)) };
        vec![tri([(0.0, 0.0), (width, 0.0), (width, height)]), tri([(0.0, 0.0), (width, height), (0.0, height)])]
    }

    fn piece_area(p: &Piece) -> f32 {
        let c = cross(sub(p.p[1], p.p[0]), sub(p.p[2], p.p[0]));
        dot(c, c).sqrt() / 2.0
    }

    #[test]
    fn every_edge_of_the_outline_makes_triangles_with_the_centre_by_detail_and_area() {
        // 100 x 150 = 15000, and 100 x 200 = 20000: the count is that of the larger from 20000
        for (height, counts) in [(150.0, [4, 4, 8]), (200.0, [4, 8, 16])] {
            let faces = flat(100.0, height);
            for (detail, want) in counts.into_iter().enumerate() {
                let pieces = cut(&faces, [30.0, 40.0, 0.0], detail, 11);
                assert_eq!(pieces.len(), want, "{height} at detail {detail}");
                let sum: f32 = pieces.iter().map(piece_area).sum();
                assert!((sum - 100.0 * height).abs() < 100.0 * height * 1e-4, "{sum}");
                for p in &pieces {
                    assert_eq!(p.p[0], [30.0, 40.0, 0.0], "each piece starts at the centre");
                    // The texture lies on the pieces as it did on the pane
                    for k in 0..3 {
                        assert!((p.uv[k][0] - p.p[k][0] / 100.0).abs() < 1e-4 && (p.uv[k][1] - p.p[k][1] / height).abs() < 1e-4);
                    }
                }
            }
        }
    }

    #[test]
    fn an_edge_is_split_between_a_quarter_and_three_quarters_of_its_length() {
        let faces = flat(100.0, 150.0);
        for seed in 0..50 {
            let pieces = cut(&faces, [50.0, 75.0, 0.0], 2, seed);
            let bottom: Vec<f32> = pieces.iter().flat_map(|p| [p.p[1], p.p[2]]).filter(|p| p[1] == 0.0 && p[0] > 0.0 && p[0] < 100.0).map(|p| p[0]).collect();
            assert!(!bottom.is_empty() && bottom.iter().all(|x| (25.0..=75.0).contains(x)), "{bottom:?}");
        }
    }

    #[test]
    fn each_piece_has_a_grey_of_its_own_and_the_same_seed_cuts_the_same() {
        let faces = flat(100.0, 200.0);
        let a = cut(&faces, [50.0, 100.0, 0.0], 2, 5);
        assert!(a.iter().all(|p| (113.0 / 255.0 - 1e-4..=148.0 / 255.0 + 1e-4).contains(&p.grey)), "{:?}", a.iter().map(|p| p.grey * 255.0).collect::<Vec<_>>());
        assert!(a.iter().any(|p| (p.grey - a[0].grey).abs() > 0.01), "the difference in grey is the crack");
        assert_eq!(a, cut(&faces, [50.0, 100.0, 0.0], 2, 5));
        assert_ne!(a, cut(&faces, [50.0, 100.0, 0.0], 2, 6));
    }

    #[test]
    fn a_bullet_cuts_round_its_point_and_a_blast_round_the_middle_and_the_first_cut_holds() {
        let faces = flat(100.0, 200.0);
        let at = [20.0, 30.0, 0.0];
        let close = |a: V3, b: V3| dot(sub(a, b), sub(a, b)) < 1e-4;
        assert!(close(Cut::new(&faces, at, Strike::Bullet, 2, 1).centre(&faces), at));
        assert!(close(Cut::new(&faces, at, Strike::Thrown, 2, 1).centre(&faces), Cut::new(&faces, at, Strike::Blast, 2, 1).centre(&faces)));
        assert!(close(Cut::new(&faces, at, Strike::Blast, 2, 1).centre(&faces), [50.0, 100.0, 0.0]));
        let mut cracks = Cracks::default();
        cracks.strike_with(3, || Cut::new(&faces, at, Strike::Bullet, 2, 1));
        let first = cracks.get(3).cloned();
        cracks.strike_with(3, || Cut::new(&faces, [80.0, 150.0, 0.0], Strike::Bullet, 2, 9));
        assert_eq!(cracks.get(3).cloned(), first, "a second hit keeps the first cut");
        assert_eq!(cracks.take(3), first);
        assert_eq!(cracks.take(3), None);
    }

    #[test]
    fn the_cut_goes_with_a_door_panes_faces() {
        let faces = flat(100.0, 200.0);
        let cut = Cut::new(&faces, [20.0, 30.0, 0.0], Strike::Bullet, 2, 1);
        let moved: Vec<PaneTri> = faces.iter().map(|t| PaneTri { p: t.p.map(|p| [p[0] + 500.0, p[1], p[2]]), uv: t.uv }).collect();
        assert!((cut.centre(&moved)[0] - 520.0).abs() < 1e-3);
        assert_eq!(cut.pieces(&moved).len(), cut.pieces(&faces).len());
    }

    fn broken(by: Strike, point: V3, damage: u32, low: bool) -> Fracture {
        let faces = flat(100.0, 200.0);
        let pieces = cut(&faces, [50.0, 100.0, 0.0], 2, 5);
        Fracture::new(0, 1.0, &pieces, by, point, damage, low, 7)
    }

    #[test]
    fn a_bullets_pieces_drop_straight_down_and_a_blasts_fly_from_its_point_spinning() {
        let f = broken(Strike::Bullet, [50.0, 100.0, 0.0], 4, false);
        assert_eq!(f.shards.len(), 16);
        for s in &f.shards {
            assert!(s.vel[0] == 0.0 && s.vel[2] == 0.0 && s.vel[1] <= 0.0 && s.vel[1] >= -320.0, "{:?}", s.vel);
            assert_eq!(s.rate, 0.0);
        }
        assert!(f.shards.iter().any(|s| s.vel[1] < -160.0), "up to 80 x the damage");
        // A thrown thing gives no push of its own
        assert!(broken(Strike::Bullet, [50.0, 100.0, 0.0], 4, false).shards.iter().all(|s| s.vel[0] == 0.0 && s.vel[2] == 0.0 && s.rate == 0.0));
        let point = [50.0, 100.0, 300.0];
        let f = broken(Strike::Blast, point, 10, false);
        for s in &f.shards {
            let away = norm(sub(s.pos, point));
            let speed = dot(s.vel, s.vel).sqrt();
            assert!(speed <= 800.0 && (speed < 1e-3 || dot(norm(s.vel), away) > 0.999), "{:?}", s.vel);
            assert!((0.35..=1.57).contains(&s.rate), "{}", s.rate);
            assert!(dot(s.axis, s.vel).abs() < 1e-2 * speed.max(1.0) && s.axis[1].abs() < 1e-3, "square to the way it goes and to up: {:?}", s.axis);
        }
    }

    fn floor(y: f32) -> impl Fn(V3, V3) -> Option<(V3, V3)> {
        move |from, to| (from[1] >= y && to[1] < y).then(|| {
            let t = (from[1] - y) / (from[1] - to[1]);
            (add(from, mul(sub(to, from), t)), [0.0, 1.0, 0.0])
        })
    }

    fn run(f: &mut Fracture, seconds: f32, hit: &dyn Fn(V3, V3) -> Option<(V3, V3)>) {
        for _ in 0..(seconds * 100.0).round() as usize {
            f.update(0.01, hit);
        }
    }

    #[test]
    fn at_low_detail_a_piece_is_gone_at_its_first_contact() {
        let mut f = broken(Strike::Bullet, [0.0; 3], 4, true);
        run(&mut f, 3.0, &floor(-50.0));
        assert!(f.done());
    }

    #[test]
    fn a_landed_piece_is_a_third_the_size_lies_off_the_floor_slides_and_goes_two_seconds_later() {
        let mut f = broken(Strike::Bullet, [0.0; 3], 4, false);
        let reach = |s: &Shard| s.corners().iter().map(|&c| dot(sub(c, s.pos), sub(c, s.pos)).sqrt()).fold(0.0, f32::max);
        let before: Vec<f32> = f.shards.iter().map(reach).collect();
        let ground = floor(-500.0);
        // Gravity and the drag bring them all down within 1.5 s
        run(&mut f, 1.5, &ground);
        assert_eq!(f.shards.len(), before.len());
        for (s, was) in f.shards.iter().zip(&before) {
            assert!(s.landed.is_some());
            assert!((reach(s) - 0.35 * was).abs() < 0.01 * was, "{} of {was}", reach(s));
            assert!((s.pos[1] - -497.0).abs() < 0.01, "3 off the floor: {}", s.pos[1]);
            assert!(s.corners().iter().all(|c| (c[1] - s.pos[1]).abs() < 0.1), "laid flat");
            assert_eq!((s.rate, s.vel[1]), (0.0, 0.0));
        }
        // Straight down leaves nothing level: it slides off, and stops below 150 a second
        assert!(f.shards.iter().any(|s| s.pos[0] != 50.0 && (s.pos[0].abs() + s.pos[2].abs()) > 1.0));
        assert!(f.shards.iter().all(|s| { let v = dot(s.vel, s.vel).sqrt(); v == 0.0 || v >= 150.0 }));
        run(&mut f, 2.0, &ground);
        assert!(f.done());
    }

    #[test]
    fn a_wall_throws_a_piece_back_and_one_that_touches_nothing_goes_after_ten_seconds() {
        let mut f = broken(Strike::Blast, [50.0, 100.0, 300.0], 10, false);
        let wall = |from: V3, to: V3| (from[2] >= -20.0 && to[2] < -20.0).then(|| ([to[0], to[1], -20.0], [0.0, 0.0, 1.0]));
        run(&mut f, 0.5, &wall);
        assert!(f.shards.iter().any(|s| s.vel[2] > 0.0), "reflected");
        assert!(f.shards.iter().all(|s| s.landed.is_none()));
        let mut f = broken(Strike::Bullet, [0.0; 3], 4, false);
        run(&mut f, 9.9, &|_, _| None);
        assert_eq!(f.shards.len(), 16);
        run(&mut f, 0.2, &|_, _| None);
        assert!(f.done());
    }

    // A pane given as a square with its front and its back on corners of their own, and a strike on its very edge
    #[test]
    fn a_cut_has_no_piece_without_area() {
        let q = [[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [100.0, 100.0, 0.0], [0.0, 100.0, 0.0]];
        let tri = |a: usize, b: usize, c: usize| PaneTri { p: [q[a], q[b], q[c]], uv: [[0.0; 2]; 3] };
        let both = [tri(0, 1, 2), tri(0, 2, 3), tri(2, 1, 0), tri(3, 2, 0)];
        let thin = |p: &Piece| length(cross(sub(p.p[1], p.p[0]), sub(p.p[2], p.p[0]))) < 1.0;
        for (faces, centre) in [(&both[..], [30.0, 40.0, 0.0]), (&both[..2], [50.0, 0.0, 0.0]), (&both[..2], [0.0, 0.0, 0.0])] {
            let pieces = cut(faces, centre, 0, 1);
            assert!(!pieces.is_empty() && !pieces.iter().any(thin), "{centre:?}: {} pieces", pieces.len());
        }
    }

    // A contact with a floor takes the speed into it and no more
    #[test]
    fn a_piece_that_lands_on_a_slope_keeps_the_speed_along_it() {
        let piece = Piece { p: [[0.0, 100.0, 0.0], [10.0, 100.0, 0.0], [0.0, 110.0, 0.0]], uv: [[0.0; 2]; 3], grey: 0.5 };
        let mut f = Fracture::new(0, 0.5, &[piece], Strike::Bullet, [0.0; 3], 4, false, 1);
        f.shards[0].vel = [0.0, -600.0, 0.0];
        let n = [0.0, 0.8, 0.6];
        f.update(0.01, &|from, _| Some((from, n)));
        let v = f.shards[0].vel;
        assert!(v[0].abs() < 0.01 && v[2] > 250.0 && (v[0] * n[0] + v[1] * n[1] + v[2] * n[2]).abs() < 0.1, "{v:?}");
    }

    // A thrown grenade or a flung piece on a pane goes by the blast rules with strength 2
    #[test]
    fn a_thrown_things_strike_cuts_round_the_middle_and_flings_the_pieces_away_spinning() {
        let q = [[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [100.0, 100.0, 0.0], [0.0, 100.0, 0.0]];
        let tri = |a: usize, b: usize, c: usize| PaneTri { p: [q[a], q[b], q[c]], uv: [[0.0; 2]; 3] };
        let faces = [tri(0, 1, 2), tri(0, 2, 3)];
        let at = [10.0, 20.0, 0.0];
        let cut = Cut::new(&faces, at, Strike::Thrown, 0, 1);
        assert_eq!(cut.centre(&faces), [50.0, 50.0, 0.0]);
        let f = Fracture::new(0, 0.5, &cut.pieces(&faces), Strike::Thrown, at, 4, false, 1);
        assert!(!f.shards.is_empty());
        for s in &f.shards {
            let speed = length(s.vel);
            assert!(speed <= 160.0 && dot(s.vel, sub(s.pos, at)) >= 0.0 && s.rate > 0.0, "{:?} {}", s.vel, s.rate);
        }
    }

    // The cut is made once, at the first strike, and the same pieces go where the pane goes
    #[test]
    fn a_panes_cut_is_made_once_and_kept() {
        let q = [[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [100.0, 100.0, 0.0], [0.0, 100.0, 0.0]];
        let tri = |a: usize, b: usize, c: usize| PaneTri { p: [q[a], q[b], q[c]], uv: [[0.0; 2]; 3] };
        let faces = [tri(0, 1, 2), tri(0, 2, 3)];
        let mut cracks = Cracks::default();
        cracks.strike_with(0, || Cut::new(&faces, [10.0, 20.0, 0.0], Strike::Bullet, 0, 1));
        cracks.strike_with(0, || panic!("cut again"));
        let pieces = cracks.get(0).unwrap().pieces(&faces);
        // Turned a quarter round the upright, and moved
        let turned = faces.map(|t| PaneTri { p: t.p.map(|p| [p[2] + 7.0, p[1] + 3.0, -p[0]]), uv: t.uv });
        let there = cracks.get(0).unwrap().pieces(&turned);
        assert_eq!(pieces.len(), there.len());
        for (a, b) in pieces.iter().zip(&there) {
            for (p, want) in b.p.iter().zip(a.p.map(|p| [p[2] + 7.0, p[1] + 3.0, -p[0]])) {
                assert!(length(sub(*p, want)) < 0.01, "{p:?} for {want:?}");
            }
        }
    }
}
