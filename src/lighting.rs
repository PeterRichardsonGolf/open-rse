//! Level lighting, as the original does it: every corner of the level is lit once at load from
//! the lights of its own room. Characters are lit as they move, by the level's ambient light and
//! two lights of the room they stand in, fading from one light to the next.
//!
//! The original runs every light colour through a gamma table (`gamma_table`) when it loads them,
//! and the sum at each corner after clamping it to 0..1. The level's ambient goes into that sum as
//! the file has it (after its fix-up); characters get it through the table.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::crp::Crp;
use crate::dmp::{Dmp, Kind, Light};
use crate::motion::quat_rotate;
use crate::map::object_room;
use crate::rlv::{self, Rlv};
use crate::sht::Sht;
use anyhow::Context;

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn unit(v: [f32; 3]) -> [f32; 3] {
    let n = dot(v, v).sqrt();
    if n > 1e-9 { [v[0] / n, v[1] / n, v[2] / n] } else { v }
}

/// How far into a light's range `p` is, as 1 at the light and 0 at the edge. None outside.
fn falloff(light: &Light, p: [f32; 3]) -> Option<f32> {
    let d = sub(p, light.position);
    let (d2, r2) = (dot(d, d), light.range * light.range);
    (d2 < r2).then(|| 1.0 - d2 / r2)
}

fn in_cone(light: &Light, p: [f32; 3]) -> bool {
    let cos = dot(unit(sub(p, light.position)), unit(light.direction));
    cos >= (light.cone_degrees.to_radians() / 2.0).cos()
}

/// What a light adds to a level corner at `p` with the unit normal `n`
fn level_light(light: &Light, p: [f32; 3], n: [f32; 3]) -> f32 {
    match light.kind {
        Kind::Directional => (-dot(light.direction, n)).max(0.0),
        Kind::Point => {
            let Some(f) = falloff(light, p) else { return 0.0 };
            if dot(sub(light.position, p), n) > 0.0 { f } else { 0.0 }
        }
        Kind::Spot => {
            let Some(f) = falloff(light, p) else { return 0.0 };
            if dot(light.direction, n) < 0.0 && in_cone(light, p) { f } else { 0.0 }
        }
    }
}

/// The height of a man's chest over his feet, where `nearest_two` weighs a light
const CHEST: f32 = 100.0;

fn chest_of(feet: [f32; 3]) -> [f32; 3] {
    [feet[0], feet[1] + CHEST, feet[2]]
}

/// The original's ActionGammaValue when none is set
pub const DEFAULT_GAMMA: f32 = 0.9;

/// The lights of the level at `map` (its `.dmp` file) through the gamma table of `gamma`; a level without the file has
/// none
pub fn of_level(map: &std::path::Path, gamma: f32) -> Lighting {
    let file = map.with_extension("dmp");
    let dmp = if crate::gamedata::resolve(&file).is_some() {
        crate::dmp::read(&file).unwrap_or_else(|e| {
            eprintln!("{e:#}");
            Dmp::none()
        })
    } else {
        Dmp::none()
    };
    Lighting::new(dmp, gamma_table(gamma))
}

/// The gamma the 3D world is lit with: the command line's, else none (1) with USE ACTION GAMMA off, else the setting,
/// else the usual one
pub fn gamma_in_force(command: Option<f32>, use_action_gamma: bool, gamma: f32) -> f32 {
    command.unwrap_or(match gamma {
        _ if !use_action_gamma => 1.0,
        g if g.is_finite() && g > 0.0 => g,
        _ => DEFAULT_GAMMA,
    })
}

/// The seconds a changed gamma must stay as it is before the level is lit with it, so that a held slider does not
/// light it at every step
const GAMMA_REST: f32 = 0.25;

/// When to light the level with the gamma asked for: at once before the first picture, else once it has rested
#[derive(Default)]
pub struct Rested {
    asked: f32,
    for_seconds: f32,
}

impl Rested {
    /// `gamma` is what is asked this frame, `dt` the seconds the last one took, `shown` whether a picture is up
    pub fn take(&mut self, gamma: f32, dt: f32, shown: bool) -> Option<f32> {
        self.for_seconds = if gamma == self.asked { self.for_seconds + dt } else { 0.0 };
        self.asked = gamma;
        (!shown || self.for_seconds >= GAMMA_REST).then_some(gamma)
    }
}

/// The gamma table of the original, for every 8-bit value: `trunc(255 * (i / 255)^(1 / gamma))`.
/// Below 1 it darkens, above 1 it brightens, 1 changes nothing.
pub fn gamma_table(gamma: f32) -> [u8; 256] {
    if gamma == 1.0 {
        return std::array::from_fn(|i| i as u8);
    }
    // The nudge keeps a value that is a whole number in exact arithmetic from truncating below it
    std::array::from_fn(|i| (255.0 * (i as f64 / 255.0).powf(1.0 / gamma as f64) + 1e-6).floor().min(255.0) as u8)
}

/// A colour value through the table, after clamping it to 0..1 and rounding it to the nearest byte
pub fn quantize(c: f32, table: &[u8; 256]) -> f32 {
    // In double precision, so that a value just under a half step stays under it
    table[(f64::from(c.clamp(0.0, 1.0)) * 255.0).round() as usize] as f32 / 255.0
}

/// How fast a light fades in or out of a character: a whole light per quarter second
const FADE_PER_SECOND: f32 = 4.0;

/// The ambient light under which a character with no light of its own has it doubled
const DIM: f32 = 0.16;

/// A light of the level by its room and its place in the room's list
type LightId = (u32, usize);

/// One light on a character: how far it has faded in, and the color it carries through a swap
#[derive(Clone, Copy, Debug)]
struct Faded {
    id: LightId,
    weight: f32,
    /// A quarter of the two lights' colors while one light is swapped for another, else black
    swap: [f32; 3],
}

/// The lights on one character (two at most) and how far each has faded in
#[derive(Default)]
struct Fade {
    lights: Vec<Faded>,
    /// What the swaps add to the character's ambient this frame
    boost: [f32; 3],
    /// The frame it was last stepped in, so that drawing a character twice in a frame steps it once
    frame: u64,
}

impl Fade {
    /// Steps the lights toward `target` by `step` (a whole light is 1). A light still wanted
    /// gains. One no longer wanted loses, carrying a quarter of its own and the first waiting
    /// light's colors; when it is gone that waiting light takes its place, starting from what the
    /// step overshot and carrying the same colors. Waiting lights come in only into a free place.
    /// The ambient gains the largest of the carried colors, scaled by how far its light is from
    /// full, judged by its brightest channel.
    fn step(&mut self, target: &[LightId], step: f32, color: impl Fn(LightId) -> [f32; 3]) {
        let old = std::mem::take(&mut self.lights);
        let mut placed: Vec<bool> = target.iter().map(|id| old.iter().any(|f| f.id == *id)).collect();
        let mut best = (0.0f32, [0.0; 3]);
        let mut weigh = |weight: f32, swap: [f32; 3]| {
            let share = swap.map(|c| c * (1.0 - weight));
            let top = share[0].max(share[1]).max(share[2]);
            if top > best.0 {
                best = (top, share);
            }
        };
        for f in old {
            if self.lights.len() >= 2 {
                break;
            }
            if target.contains(&f.id) {
                let weight = f.weight + step;
                if weight <= 1.0 {
                    weigh(weight, f.swap);
                }
                self.lights.push(Faded { weight: weight.min(1.0), ..f });
                continue;
            }
            let waiting = placed.iter().position(|p| !p);
            let swap = waiting.map_or([0.0; 3], |j| {
                let (a, b) = (color(f.id), color(target[j]));
                [0, 1, 2].map(|k| 0.25 * (a[k] + b[k]))
            });
            let weight = f.weight - step;
            if weight > 0.0 {
                weigh(weight, swap);
                self.lights.push(Faded { id: f.id, weight, swap });
            } else if let Some(j) = waiting {
                let weight = (-weight).min(1.0);
                weigh(weight, swap);
                self.lights.push(Faded { id: target[j], weight, swap });
                placed[j] = true;
            }
        }
        for (j, &id) in target.iter().enumerate() {
            if !placed[j] && self.lights.len() < 2 {
                self.lights.push(Faded { id, weight: step, swap: [0.0; 3] });
                placed[j] = true;
            }
        }
        self.boost = best.1;
    }
}

/// The colour of a footprint's corners: twice the level's ambient light as it is held, stopped at white, and half grey
/// in a level without one
pub fn print_color(lighting: Option<&Lighting>) -> [f32; 3] {
    lighting.map_or([0.5; 3], |l| l.ambient.map(|c| (2.0 * c).min(1.0)))
}

/// A thing lit once where it is placed: a remote device, or one of the mission's objects
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Thing {
    /// By its place in the mission's list
    Object(usize),
    /// By who put it down and when
    Device { by: usize, made: u32 },
}

/// A placed thing with the model it shows: a new model is lit anew
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PlacedKey {
    pub thing: Thing,
    pub file: String,
}

impl PlacedKey {
    pub fn object(i: usize, file: &str) -> PlacedKey {
        PlacedKey { thing: Thing::Object(i), file: file.to_string() }
    }
}

pub struct Lighting {
    /// The level's ambient light, fixed up and through the gamma table: what characters get
    pub ambient: [f32; 3],
    /// The same before the table: what every baked corner starts from
    level_ambient: [f32; 3],
    rooms: HashMap<u32, Vec<Light>>,
    /// Each room's lights' colours before the table, in the same order
    file_diffuse: HashMap<u32, Vec<[f32; 3]>>,
    table: [u8; 256],
    /// Whether characters are lit by the level's lights (the original's DynamicLighting); off, they
    /// have a flat 0.5 and no lights
    dynamic: Cell<bool>,
    /// The frame's length, and its number
    dt: Cell<f32>,
    frame: Cell<u64>,
    fades: RefCell<HashMap<u32, Fade>>,
    /// The level's table of the lights that fall on a man in each part of each room, where it has one that fits
    cells: Option<Rlv>,
    /// The corners' colours of the things lit where they were placed
    placed: RefCell<HashMap<PlacedKey, Rc<Vec<[f32; 3]>>>>,
}

impl Lighting {
    /// The lights by the number of the room they are in. Lights in a room that has no number are
    /// left out. The ambient and every light's colour go through `table` (see `gamma_table`).
    pub fn new(dmp: Dmp, table: [u8; 256]) -> Lighting {
        let mut rooms: HashMap<u32, Vec<Light>> = HashMap::new();
        let mut file_diffuse: HashMap<u32, Vec<[f32; 3]>> = HashMap::new();
        for mut light in dmp.lights {
            if let Some(room) = object_room(&light.room) {
                file_diffuse.entry(room).or_default().push(light.diffuse);
            }
            light.diffuse = light.diffuse.map(|c| quantize(c, &table));
            if let Some(room) = object_room(&light.room) {
                rooms.entry(room).or_default().push(light);
            }
        }
        Lighting {
            ambient: dmp.ambient.map(|c| quantize(c, &table)),
            level_ambient: dmp.ambient,
            rooms,
            file_diffuse,
            table,
            dynamic: Cell::new(true),
            dt: Cell::new(0.0),
            frame: Cell::new(0),
            fades: RefCell::new(HashMap::new()),
            cells: None,
            placed: RefCell::new(HashMap::new()),
        }
    }

    /// Puts the ambient and every light's colour through the gamma table of `gamma`, as `new` does, and forgets the
    /// colours of the things lit where they stand. The table of cells, the fades and the frame stay. Whether the
    /// table changed; `bake` again if it did
    pub fn set_gamma(&mut self, gamma: f32) -> bool {
        let table = gamma_table(gamma);
        if table == self.table {
            return false;
        }
        for (room, lights) in &mut self.rooms {
            for (light, file) in lights.iter_mut().zip(&self.file_diffuse[room]) {
                light.diffuse = file.map(|c| quantize(c, &table));
            }
        }
        self.ambient = self.level_ambient.map(|c| quantize(c, &table));
        self.table = table;
        self.placed.borrow_mut().clear();
        true
    }

    /// Starts a frame: how long it is, and whether characters are lit by lights at all
    pub fn begin_frame(&self, dt: f32, dynamic: bool) {
        self.dt.set(dt);
        self.dynamic.set(dynamic);
        self.frame.set(self.frame.get() + 1);
    }

    /// Reads the table beside the level's map `map`, whose `.sht` is `sht`. A level without the table, or with one
    /// that does not fit its `.sht` or its lights, goes by `nearest_two`, which one line of the log says.
    pub fn load_cells(&mut self, map: &std::path::Path, sht: Option<&Sht>) {
        let read = || -> anyhow::Result<Rlv> {
            let path = rlv::beside(map).context("there is no .rlv")?;
            let sht = sht.context("there is no .sht")?;
            rlv::parse(&crate::gamedata::read(&path)?, &sht.rooms, &|room| self.lights_of(room).len())
        };
        match read() {
            Ok(table) => self.cells = Some(table),
            Err(e) => println!("a man's two lights are picked by their strength on him: {e:#}"),
        }
    }

    /// The lights of a man of `radius` standing in `room` with his feet at `feet`: those the table names for the
    /// cell under the low corner of his box, else those that reach his chest the most
    fn mans(&self, room: Option<u32>, feet: [f32; 3], radius: f32) -> Vec<LightId> {
        let low = [feet[0] - radius, feet[1], feet[2] - radius];
        match room.and_then(|r| Some((r, self.cells.as_ref()?.picks(r, low)?))) {
            Some((room, picks)) => picks.into_iter().flatten().map(|i| (room, i)).collect(),
            None => self.nearest_two(room, chest_of(feet)),
        }
    }

    /// The light on a man of `radius` with his feet at `feet` in `room`, its lights at full strength
    pub fn man(&self, room: Option<u32>, feet: [f32; 3], radius: f32) -> CharacterLight {
        self.full(&self.mans(room, feet, radius), chest_of(feet))
    }

    /// The same for the man `key` names, fading from the lights he had to these over a quarter second. Call
    /// `begin_frame` once a frame first.
    pub fn man_keyed(&self, key: u32, room: Option<u32>, feet: [f32; 3], radius: f32) -> CharacterLight {
        self.faded(key, self.mans(room, feet, radius), chest_of(feet))
    }

    fn lights_of(&self, room: u32) -> &[Light] {
        self.rooms.get(&room).map(Vec::as_slice).unwrap_or_default()
    }

    /// The two lights of `room` that reach `chest` the most: for things that are no men, for the Elite AI's
    /// reading of the dark, and for men in a level without a table that fits (`load_cells`)
    fn nearest_two(&self, room: Option<u32>, chest: [f32; 3]) -> Vec<LightId> {
        let mut best: Vec<(f32, LightId)> = Vec::with_capacity(3);
        let Some(room) = room else { return Vec::new() };
        for (i, light) in self.lights_of(room).iter().enumerate() {
            let reach = match light.kind {
                Kind::Directional => 1.0,
                _ => falloff(light, chest).unwrap_or(0.0),
            };
            let strength = reach * light.diffuse.iter().sum::<f32>();
            if strength > 0.0 {
                best.push((strength, (room, i)));
                best.sort_by(|a, b| b.0.total_cmp(&a.0));
                best.truncate(2);
            }
        }
        best.into_iter().map(|(_, id)| id).collect()
    }

    fn light(&self, (room, i): LightId) -> &Light {
        &self.rooms[&room][i]
    }

    /// The light for a character in `room` with its chest at `chest`, its lights at full strength
    pub fn character(&self, room: Option<u32>, chest: [f32; 3]) -> CharacterLight {
        self.full(&self.nearest_two(room, chest), chest)
    }

    fn full(&self, picks: &[LightId], chest: [f32; 3]) -> CharacterLight {
        let first = picks.first().map(|&id| (self.light(id).position, self.light(id).range));
        if !self.dynamic.get() {
            return self.unlit(first);
        }
        let lights = picks.iter().map(|&id| (self.light(id).clone(), 1.0)).collect();
        self.assemble(lights, [0.0; 3], chest, first)
    }

    /// The same for the character `key` names, fading from the lights it had to these over a
    /// quarter second. Call `begin_frame` once a frame first.
    pub fn character_keyed(&self, key: u32, room: Option<u32>, chest: [f32; 3]) -> CharacterLight {
        self.faded(key, self.nearest_two(room, chest), chest)
    }

    fn faded(&self, key: u32, target: Vec<LightId>, chest: [f32; 3]) -> CharacterLight {
        let first = target.first().map(|&id| (self.light(id).position, self.light(id).range));
        if !self.dynamic.get() {
            return self.unlit(first);
        }
        let mut fades = self.fades.borrow_mut();
        let fresh = !fades.contains_key(&key);
        let fade = fades.entry(key).or_default();
        if fresh || fade.frame != self.frame.get() {
            // A new character takes its lights at once
            let step = if fresh { 1.0 } else { self.dt.get() * FADE_PER_SECOND };
            fade.step(&target, step, |id| self.light(id).diffuse);
            fade.frame = self.frame.get();
        }
        let lights = fade.lights.iter().map(|f| (self.light(f.id).clone(), f.weight)).collect();
        self.assemble(lights, fade.boost, chest, first)
    }

    /// With dynamic lighting off: a flat 0.5 and no lights, a flashing gun's neither. The foot shadow still
    /// falls from the room's lamp (`first_light`)
    fn unlit(&self, first_light: Option<([f32; 3], f32)>) -> CharacterLight {
        CharacterLight { ambient: [0.5; 3], lights: Vec::new(), tint: [0.5; 3], sum: [0.5; 3], dark: 1.0, muzzle: None, first_light, flat: true }
    }

    /// The character's light from lights and how strong each is (1 for a full light). Each light
    /// brings its color and its own ambient, both scaled by how far it has faded in. The ambient
    /// is the level's plus the lights' own and what a swap of lights adds (`boost`), or with no
    /// light the level's, doubled if it is dim.
    fn assemble(&self, weighted: Vec<(Light, f32)>, boost: [f32; 3], chest: [f32; 3], first_light: Option<([f32; 3], f32)>) -> CharacterLight {
        let lights: Vec<Light> = weighted.into_iter().map(|(l, w)| Light { diffuse: l.diffuse.map(|c| c * w), ambient: l.ambient.map(|c| c * w), ..l }).collect();
        let mut ambient = self.ambient;
        if lights.is_empty() {
            if ambient.iter().all(|&c| c < DIM) {
                ambient = ambient.map(|c| c * 2.0);
            }
        } else {
            ambient = [0, 1, 2].map(|k| ambient[k] + boost[k]);
            for l in &lights {
                for k in 0..3 {
                    ambient[k] += l.ambient[k];
                }
            }
        }
        // A gun has no normals, so it takes one color with half of each light. The half is our
        // guess at the angle, not the original's.
        let mut tint = ambient;
        for l in &lights {
            let reach = if l.kind == Kind::Directional { 1.0 } else { falloff(l, chest).unwrap_or(0.0) };
            for k in 0..3 {
                tint[k] += 0.5 * reach * l.diffuse[k];
            }
        }
        CharacterLight { ambient, lights, tint: tint.map(|c| c.min(1.0)), sum: tint, dark: 1.0, muzzle: None, first_light, flat: false }
    }
}

/// The light on one character, in the space of the level or (after `local`) of the character's own
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterLight {
    ambient: [f32; 3],
    lights: Vec<Light>,
    /// One color for the whole character, for what is drawn without normals
    pub tint: [f32; 3],
    // The same before it is cut at full
    sum: [f32; 3],
    /// How bright the view it is drawn in is (`darkened`)
    pub dark: f32,
    /// A white light with no falloff, where a gun is flashing
    muzzle: Option<[f32; 3]>,
    /// Where the character's first light is, and its range, in the level's space whatever `local` does
    pub first_light: Option<([f32; 3], f32)>,
    /// Dynamic lighting is off: no light falls on him
    flat: bool,
}

impl CharacterLight {
    /// The same light seen from a character standing at `feet`, turned `yaw_degrees` about the
    /// up axis and scaled by `scale`
    pub fn local(&self, feet: [f32; 3], yaw_degrees: f32, scale: [f32; 3]) -> CharacterLight {
        let (s, c) = yaw_degrees.to_radians().sin_cos();
        let size = (scale[0] + scale[1] + scale[2]) / 3.0;
        // The inverse of the turn: the model's x and z carried back
        let turn = |v: [f32; 3]| [c * v[0] - s * v[2], v[1], s * v[0] + c * v[2]];
        let lights = self.lights.iter().map(|l| Light {
            position: turn(sub(l.position, feet)).map(|v| v / size),
            // Ours: the direction turns with the character like the positions; whether the
            // original keeps it in the level's space is not known yet
            direction: turn(l.direction),
            range: l.range / size,
            ..l.clone()
        }).collect();
        let muzzle = self.muzzle.map(|m| turn(sub(m, feet)).map(|v| v / size));
        CharacterLight { ambient: self.ambient, lights, tint: self.tint, sum: self.sum, dark: self.dark, muzzle, first_light: self.first_light, flat: self.flat }
    }

    /// The same light in a view drawn at `b` of its colours
    pub fn darkened(self, b: f32) -> CharacterLight {
        if b >= 1.0 {
            return self;
        }
        let sum = self.sum.map(|c| c * b);
        CharacterLight {
            ambient: self.ambient.map(|c| c * b),
            lights: self.lights.into_iter().map(|l| Light { diffuse: l.diffuse.map(|c| c * b), ..l }).collect(),
            tint: sum.map(|c| c.min(1.0)),
            sum,
            dark: b,
            ..self
        }
    }

    /// The same light with a muzzle flash at `point`
    pub fn with_muzzle(mut self, point: [f32; 3]) -> CharacterLight {
        if self.flat {
            return self;
        }
        self.muzzle = Some(point);
        self.tint = self.flash_tint();
        self
    }

    /// The gun's color while it flashes. It has no normals to light by angle, so it gets a flat
    /// boost. The 0.5 is our guess, not the original's.
    pub fn flash_tint(&self) -> [f32; 3] {
        self.sum.map(|c| (c + 0.5 * self.dark).min(1.0))
    }

    fn at(&self, p: [f32; 3], n: [f32; 3]) -> [f32; 3] {
        let mut color = self.ambient;
        for l in &self.lights {
            let k = match l.kind {
                Kind::Directional => (-dot(l.direction, n)).max(0.0),
                // The cosine alone: a point light on a character does not fade with distance
                Kind::Point => dot(unit(sub(l.position, p)), n).max(0.0),
                // Ours: the original's spot on a character has its own cone falloff, not known yet
                Kind::Spot => match falloff(l, p) {
                    Some(f) if in_cone(l, p) => dot(unit(sub(l.position, p)), n).max(0.0) * f,
                    _ => 0.0,
                },
            };
            for i in 0..3 {
                color[i] += k * l.diffuse[i];
            }
        }
        if let Some(m) = self.muzzle {
            let k = dot(unit(sub(m, p)), n).max(0.0) * self.dark;
            color = color.map(|c| c + k);
        }
        color.map(|c| c.clamp(0.0, 1.0))
    }

    /// A color for each corner of the posed model, three floats each, in the order the parts'
    /// triangles come. Each corner is lit by the model's own smooth normal, turned with its bone
    /// (`turns` is empty for an unposed model).
    pub fn corner_colors(&self, model: &Crp, verts: &[[f32; 3]], turns: &[[f32; 4]], out: &mut Vec<f32>) {
        out.clear();
        for part in &model.parts {
            for (t, normals) in part.triangles.iter().zip(&part.corner_normals) {
                for k in 0..3 {
                    let v = t[k] as usize;
                    let n = match turns.get(v) {
                        Some(&q) => unit(quat_rotate(q, normals[k])),
                        None => normals[k],
                    };
                    out.extend(self.at(verts[v], n));
                }
            }
        }
    }
}

/// The color of each corner of each face of each part of each object of a level, in the order of
/// the faces: `colors[object][part][face]`. A door's leaf is one model that every door of its kind
/// shares, set where each stands by its own matrix, so each door has its own colors:
/// `doors[door][part][face]`, in the order of `door::doors`; the objects with records of their own likewise,
/// `objects[object][whole, broken][part][face]`, in the order of `Level::map_objects`.
pub struct Baked {
    pub colors: Vec<Vec<Vec<[[f32; 3]; 3]>>>,
    pub doors: Vec<Vec<Vec<[[f32; 3]; 3]>>>,
    pub objects: Vec<[Vec<Vec<[[f32; 3]; 3]>>; 2]>,
}

impl Baked {
    /// How bright each room's own surfaces are drawn, by its number: the mean of their corners' light, each face by
    /// its size
    pub fn room_levels(&self, level: &dyn crate::level::Level, visibility: &crate::visibility::Visibility) -> HashMap<u32, f32> {
        let objects = level.drawn().objects;
        let numbers = (0..level.rooms().rooms.len()).filter_map(|i| visibility.number_of(i));
        numbers.filter_map(|room| {
            let (mut area, mut sum) = (0.0, 0.0);
            for &o in visibility.objects_of(room) {
                let at = |v: u16| { let p = &objects[o].vertices[v as usize]; [p.x, p.y, p.z] };
                for (data, colors) in objects[o].object_datas.iter().zip(&self.colors[o]) {
                    for (&(a, b, c), corners) in data.faces.face_indices.iter().zip(colors) {
                        let (u, v) = (sub(at(b), at(a)), sub(at(c), at(a)));
                        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                        let size = dot(n, n).sqrt();
                        let light = corners.iter().flatten().sum::<f32>() / corners.as_flattened().len() as f32;
                        area += size;
                        sum += size * light;
                    }
                }
            }
            (area > 0.0).then(|| (room, sum / area))
        }).collect()
    }
}

/// Where a corner of a model and its normal stand in the world
type Place<'a> = &'a dyn Fn([f32; 3], [f32; 3]) -> ([f32; 3], [f32; 3]);

/// A corner and its normal of a model standing at the column-major matrix `m`: the normal goes by the turn alone
fn stood(m: &crate::mapobject::Matrix, p: [f32; 3], n: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let column: [[f32; 3]; 3] = std::array::from_fn(|k| unit([m[k * 4], m[k * 4 + 1], m[k * 4 + 2]]));
    (crate::mapobject::placed(m, p), unit(std::array::from_fn(|k| column[0][k] * n[0] + column[1][k] * n[1] + column[2][k] * n[2])))
}

fn center(vertices: &[crate::map::Vertex]) -> [f32; 3] {
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for v in vertices {
        for (k, c) in [v.x, v.y, v.z].into_iter().enumerate() {
            lo[k] = lo[k].min(c);
            hi[k] = hi[k].max(c);
        }
    }
    [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0)
}

/// For each material of a level, the glow of its texture, if any: a corner with it is that grey
/// (through the table) and no light reaches it. The glow belongs to the texture, so every
/// material using a texture glows if one of them gives it a glow (the last one's strength), and a
/// material with no texture (`none`, `null`, or a name with `none` in it) has none.
pub fn self_lit(materials: &[crate::map::Material]) -> Vec<Option<f32>> {
    let mut glow: HashMap<String, f32> = HashMap::new();
    let key = |m: &crate::map::Material| m.filename.to_lowercase();
    for m in materials {
        let name = key(m);
        if m.emissive_strength > 0.0 && !name.is_empty() && name != "null" && !name.contains("none") {
            glow.insert(name, m.emissive_strength);
        }
    }
    materials.iter().map(|m| glow.get(&key(m)).copied()).collect()
}

impl Lighting {
    /// A level corner at `p` with the unit normal `n`, lit by `lights`
    fn corner(&self, lights: &[&Light], p: [f32; 3], n: [f32; 3]) -> [f32; 3] {
        self.sum(self.level_ambient, lights, p, n)
    }

    /// The colour of each corner (its place and unit normal) of a thing placed in `room`: the ambient as it is held
    /// and every light of the room
    pub fn placed_colors(&self, room: Option<u32>, corners: &[([f32; 3], [f32; 3])]) -> Vec<[f32; 3]> {
        let lights: Vec<&Light> = room.map(|r| self.lights_of(r)).unwrap_or_default().iter().collect();
        corners.iter().map(|&(p, n)| self.sum(self.ambient, &lights, p, n)).collect()
    }

    /// The colours of the thing `key` names, worked out by `light` only while none are kept
    pub fn placed_once(&self, key: &PlacedKey, light: impl FnOnce() -> Vec<[f32; 3]>) -> Rc<Vec<[f32; 3]>> {
        if let Some(colors) = self.placed.borrow().get(key) {
            return colors.clone();
        }
        let colors = Rc::new(light());
        self.placed.borrow_mut().insert(key.clone(), colors.clone());
        colors
    }

    /// Forgets the colours of the things `there` says are gone
    pub fn keep_placed(&self, there: impl Fn(&PlacedKey) -> bool) {
        self.placed.borrow_mut().retain(|k, _| there(k));
    }

    /// A colour of a model's file as it is shown
    pub fn through_table(&self, color: [f32; 3]) -> [f32; 3] {
        color.map(|c| quantize(c, &self.table))
    }

    fn sum(&self, from: [f32; 3], lights: &[&Light], p: [f32; 3], n: [f32; 3]) -> [f32; 3] {
        let mut color = from;
        for l in lights {
            let k = level_light(l, p, n);
            for c in 0..3 {
                color[c] += k * l.diffuse[c];
            }
        }
        color.map(|c| quantize(c, &self.table))
    }

    /// One object's corners lit by `lights`. A door's leaf is modelled in its own space, and is lit
    /// where its door puts it shut, with its normals turned the same way. A glowing material's
    /// corners (`glow`, see `self_lit`) are its glow through the table instead.
    fn bake_object(&self, object: &crate::map::Object, lights: &[&Light], place: Option<Place>, glow: &[Option<f32>]) -> Vec<Vec<[[f32; 3]; 3]>> {
        object.object_datas.iter().map(|od| {
            if let Some(e) = glow.get(od.material as usize).copied().flatten() {
                return vec![[[quantize(e, &self.table); 3]; 3]; od.faces.face_indices.len()];
            }
            let faces = od.faces.face_indices.iter().zip(&od.faces.texture_indices).enumerate();
            faces.map(|(f, (&(v0, v1, v2), &(t0, t1, t2)))| {
                let corner = |v: u16, t: u16| {
                    let p = &object.vertices[v as usize];
                    let p = [p.x, p.y, p.z];
                    let n = od.texture_vertices.normals.get(t as usize).map(|n| unit([n.x, n.y, n.z]))
                        .filter(|n| dot(*n, *n) > 0.5)
                        .unwrap_or_else(|| od.faces.normals.get(f).map_or([0.0; 3], |n| [n.x, n.y, n.z]));
                    let (p, n) = place.map_or((p, n), |place| place(p, n));
                    self.corner(lights, p, n)
                };
                [corner(v0, t0), corner(v1, t1), corner(v2, t2)]
            }).collect()
        }).collect()
    }

    /// Light every corner of the level once. An object takes the lights of the room its name
    /// starts with; the door of the next room near a portal takes a room's point and spot lights too.
    pub fn bake(&self, level: &dyn crate::level::Level) -> Baked {
        let objects = level.drawn().objects;
        let glow = self_lit(&level.drawn().materials.materials);
        let doors = crate::door::doors(level);
        let mut next_door: HashMap<usize, Vec<&Light>> = HashMap::new();
        for light in self.rooms.values().flatten().filter(|l| l.kind != Kind::Directional) {
            let Some(room) = object_room(&light.room) else { continue };
            for portal in level.portals().iter().filter(|p| p.room == room && !p.coordinates.is_empty()) {
                let n = portal.coordinates.len() as f32;
                let at = portal.coordinates.iter().fold([0.0; 3], |s, v| [s[0] + v.x / n, s[1] + v.y / n, s[2] + v.z / n]);
                for (i, o) in objects.iter().enumerate() {
                    if object_room(&o.name) == Some(portal.opposite_room) && o.name.to_lowercase().contains("door") {
                        let d = sub(center(&o.vertices), at);
                        let door = next_door.entry(i).or_default();
                        // Two portals near one door must not light it twice
                        if dot(d, d) < 10000.0 && !door.iter().any(|l| std::ptr::eq(*l, light)) {
                            door.push(light);
                        }
                    }
                }
            }
        }
        let colors = objects.iter().enumerate().map(|(i, object)| {
            let own = object_room(&object.name).map(|r| self.lights_of(r)).unwrap_or_default();
            let lights: Vec<&Light> = own.iter().chain(next_door.get(&i).into_iter().flatten().copied()).collect();
            self.bake_object(object, &lights, None, &glow)
        }).collect();
        // A door belongs to the room its own name starts with, and the portal it stands in also
        // takes the point and spot lights of the room on the other side
        let doors = doors.iter().map(|d| {
            let own = object_room(&d.name);
            let mut lights: Vec<&Light> = own.map(|r| self.lights_of(r)).unwrap_or_default().iter().collect();
            for &r in d.rooms.iter().filter(|&&r| Some(r) != own) {
                lights.extend(self.lights_of(r).iter().filter(|l| l.kind != Kind::Directional));
            }
            let shut = |p: [f32; 3], n: [f32; 3]| (d.place(p, 0.0), unit(std::array::from_fn(|k| d.axes[0][k] * n[0] + d.axes[1][k] * n[1] + d.axes[2][k] * n[2])));
            self.bake_object(&objects[d.model_index], &lights, Some(&shut), &glow)
        }).collect();
        // An object with a record of its own takes the lamps of its room where it stands, and broken where the
        // broken one does; one with a door in its name takes a portal's as a door's leaf does
        let own_objects = level.map_objects().iter().map(|o| {
            let own = o.room.map(|r| self.lights_of(r)).unwrap_or_default();
            let lit = |model: Option<usize>, at: &crate::mapobject::Matrix| {
                let Some(object) = model.map(|i| &objects[i]) else { return Vec::new() };
                let mut lights: Vec<&Light> = own.iter().collect();
                if o.name.to_lowercase().contains("door") {
                    let middle = crate::mapobject::placed(at, center(&object.vertices));
                    for light in self.rooms.values().flatten().filter(|l| l.kind != Kind::Directional) {
                        let Some(room) = object_room(&light.room) else { continue };
                        let near = level.portals().iter().any(|p| {
                            let n = p.coordinates.len() as f32;
                            p.room == room && Some(p.opposite_room) == o.room && !p.coordinates.is_empty() && {
                                let at = p.coordinates.iter().fold([0.0; 3], |s, v| [s[0] + v.x / n, s[1] + v.y / n, s[2] + v.z / n]);
                                let d = sub(middle, at);
                                dot(d, d) < 100.0 * 100.0
                            }
                        });
                        if near {
                            lights.push(light);
                        }
                    }
                }
                let place = |p: [f32; 3], n: [f32; 3]| stood(at, p, n);
                self.bake_object(object, &lights, Some(&place), &glow)
            };
            [lit(o.model, &o.at), o.broken_at.as_ref().map_or_else(Vec::new, |at| lit(o.broken_model.or(o.model), at))]
        }).collect();
        Baked { colors, doors, objects: own_objects }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crp::Part;

    fn light(kind: Kind) -> Light {
        Light { room: "1".into(), name: "l".into(), kind, direction: [0.0, -1.0, 0.0], position: [0.0, 100.0, 0.0], cone_degrees: 90.0, range: 200.0, diffuse: [1.0, 0.5, 0.0], ambient: [0.0; 3] }
    }

    fn dmp(ambient: [f32; 3], lights: Vec<Light>) -> Dmp {
        Dmp { ambient, lights }
    }

    fn lighting(ambient: [f32; 3], lights: Vec<Light>) -> Lighting {
        Lighting::new(dmp(ambient, lights), gamma_table(1.0))
    }

    /// Room 1 with two lamps, one at the man's feet and one far off, and a table of two cells along x naming
    /// for the first only the far lamp and for the second none
    fn tabled() -> Lighting {
        tabled_at(1.0)
    }

    fn tabled_at(gamma: f32) -> Lighting {
        let near = light(Kind::Point);
        let mut far = light(Kind::Point);
        far.position = [900.0, 100.0, 0.0];
        far.diffuse = [0.1; 3];
        let mut lit = Lighting::new(dmp([0.3; 3], vec![near, far]), gamma_table(gamma));
        let room = crate::sht::Room { name: "1".into(), bounds: [-100.0, 0.0, -100.0, 990.0, 290.0, 90.0], cells: [2, 1, 1], ..Default::default() };
        let mut bytes: Vec<u8> = [1u32, 1, 2].iter().flat_map(|w| w.to_le_bytes()).collect();
        bytes.extend(b"1\0");
        bytes.extend([1i16, -1, -1, -1].iter().flat_map(|v| v.to_le_bytes()));
        lit.cells = Some(rlv::parse(&bytes, &[room], &|_| 2).unwrap());
        lit
    }

    #[test]
    fn a_man_takes_the_lights_of_the_cell_under_the_low_corner_of_his_box() {
        let lit = tabled();
        let man = lit.man(Some(1), [0.0; 3], 30.0);
        assert_eq!(man.lights.len(), 1);
        assert_eq!(man.first_light.map(|l| l.0), Some([900.0, 100.0, 0.0]), "the far lamp, as the table says");
        // The second cell begins 550 units up from the box's low side, at 450: his low corner, not his middle,
        // decides
        assert_eq!(lit.man(Some(1), [479.0, 0.0, 0.0], 30.0).lights.len(), 1);
        assert!(lit.man(Some(1), [481.0, 0.0, 0.0], 30.0).lights.is_empty(), "a cell with none");
        lit.begin_frame(1.0 / 60.0, true);
        assert_eq!(lit.man_keyed(4, Some(1), [0.0; 3], 30.0), man);
    }

    #[test]
    fn what_is_no_man_and_the_elite_reading_keep_the_strongest_lights() {
        let (with, mut without) = (tabled(), tabled());
        without.cells = None;
        for i in 0..50 {
            let chest = [i as f32 * 20.0 - 100.0, 100.0, 0.0];
            assert_eq!(with.character(Some(1), chest), without.character(Some(1), chest), "at {chest:?}");
        }
        assert_eq!(without.man(Some(1), [0.0; 3], 30.0), without.character(Some(1), [0.0, 100.0, 0.0]), "no table, the old pick");
    }

    #[test]
    fn every_level_s_table_fits_its_grid_and_its_lights() {
        let Ok(levels) = std::fs::read_dir("data/map") else { return };
        let mut read = 0;
        for dir in levels.flatten() {
            let Some(map) = std::fs::read_dir(dir.path()).into_iter().flatten().flatten().map(|e| e.path())
                .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map"))) else { continue };
            let (Some(_), Some(sht)) = (rlv::beside(&map), crate::sht::beside(&map)) else { continue };
            let level = crate::map::read(&map).unwrap();
            let graph = crate::sht::parse(&std::fs::read(sht).unwrap(), level.portals.portals.len()).unwrap();
            let mut lit = of_level(&map, DEFAULT_GAMMA);
            lit.load_cells(&map, Some(&graph));
            let table = lit.cells.as_ref().unwrap_or_else(|| panic!("{}", map.display()));
            if map.file_stem().is_some_and(|s| s.eq_ignore_ascii_case("cl08")) {
                assert_eq!(table.without_light(1), Some((832, 864)));
            }
            read += 1;
        }
        assert!(read > 100, "{read} tables");
    }

    #[test]
    fn a_new_gamma_lights_as_a_fresh_start_with_it_and_keeps_the_table_of_cells() {
        let mut lit = tabled();
        lit.placed_once(&PlacedKey::object(0, "a"), || vec![[0.5; 3]]);
        assert!(lit.set_gamma(1.8));
        let fresh = tabled_at(1.8);
        assert_eq!(lit.man(Some(1), [0.0; 3], 30.0), fresh.man(Some(1), [0.0; 3], 30.0), "the same cell's lamp");
        assert_eq!(lit.ambient, fresh.ambient);
        assert_eq!(lit.rooms[&1].iter().map(|l| l.diffuse).collect::<Vec<_>>(), fresh.rooms[&1].iter().map(|l| l.diffuse).collect::<Vec<_>>());
        assert_eq!(lit.through_table([0.5; 3]), fresh.through_table([0.5; 3]));
        assert_eq!(lit.placed_once(&PlacedKey::object(0, "a"), || vec![[0.25; 3]])[0], [0.25; 3], "lit anew");
        assert!(!lit.set_gamma(1.8), "the same again changes nothing");
    }

    #[test]
    fn the_gamma_in_force_is_the_command_lines_else_none_with_the_switch_off_else_the_setting() {
        assert_eq!(gamma_in_force(Some(1.6), false, 2.0), 1.6);
        assert_eq!(gamma_in_force(None, false, 2.0), 1.0);
        assert_eq!(gamma_in_force(None, true, 2.0), 2.0);
        assert_eq!(gamma_in_force(None, true, 0.0), DEFAULT_GAMMA);
    }

    #[test]
    fn a_held_slider_lights_the_level_once_it_has_rested() {
        let mut rest = Rested::default();
        assert_eq!(rest.take(0.9, 0.0, false), Some(0.9), "before the first picture, at once");
        assert_eq!(rest.take(1.0, 0.1, true), None);
        assert_eq!(rest.take(1.1, 0.1, true), None, "still moving");
        assert_eq!(rest.take(1.1, 0.2, true), None);
        assert_eq!(rest.take(1.1, 0.1, true), Some(1.1));
    }

    #[test]
    fn a_print_is_twice_the_ambient_as_it_is_held_and_no_brighter_than_white() {
        let held = |ambient| print_color(Some(&Lighting::new(dmp(ambient, vec![]), gamma_table(0.9))));
        let got = held([0.119, 0.114, 0.150]);
        assert!([0.180, 0.173, 0.235].iter().zip(got).all(|(w, g)| (w - g).abs() < 0.001), "{got:?}");
        assert_eq!(held([0.6, 0.7, 0.9]), [1.0; 3], "over a half it stops at white");
        assert_eq!(print_color(None), [0.5; 3], "no ambient light");
    }

    // The nearest print of the owner's picture and the snow beside it, at the one alpha fitted to it
    #[test]
    fn a_print_over_snow_is_as_dark_as_the_originals_picture_has_it() {
        let lit = Lighting::new(dmp([0.119, 0.114, 0.150], vec![]), gamma_table(0.9));
        let color = print_color(Some(&lit));
        let (snow, texture, alpha) = ([93.9, 97.6, 154.0], [218.0, 232.0, 232.0], 0.30);
        let got: [f32; 3] = std::array::from_fn(|k| snow[k] * (1.0 - alpha) + alpha * texture[k] * color[k]);
        assert!([77.5, 80.3, 124.0].iter().zip(got).all(|(w, g): (&f32, f32)| (w - g).abs() < 1.0), "{got:?}");
    }

    #[test]
    fn a_thing_lit_where_it_is_placed_starts_from_the_held_ambient_and_takes_its_rooms_lights() {
        let t = gamma_table(0.9);
        let mut l = light(Kind::Point);
        l.diffuse = [0.5; 3];
        let lit = Lighting::new(dmp([0.2; 3], vec![l]), t);
        let up = ([0.0; 3], [0.0, 1.0, 0.0]);
        let ambient = quantize(0.2, &t);
        assert_eq!(lit.placed_colors(None, &[up]), vec![[quantize(ambient, &t); 3]], "no room: the ambient alone, through the table again");
        assert_eq!(lit.placed_colors(Some(1), &[up]), vec![[quantize(ambient + quantize(0.5, &t) * 0.75, &t); 3]]);
    }

    #[test]
    fn a_placed_things_colours_are_worked_out_once_while_it_is_there() {
        let lit = lighting([0.1; 3], vec![]);
        let key = PlacedKey::object(3, "switch_up.rob");
        assert_eq!(*lit.placed_once(&key, || vec![[0.2; 3]]), vec![[0.2; 3]]);
        assert_eq!(*lit.placed_once(&key, || vec![[0.9; 3]]), vec![[0.2; 3]], "once");
        assert_eq!(*lit.placed_once(&PlacedKey::object(3, "switch_down.rob"), || vec![[0.9; 3]]), vec![[0.9; 3]], "again when its model changes");
        lit.keep_placed(|_| false);
        assert_eq!(*lit.placed_once(&key, || vec![[0.7; 3]]), vec![[0.7; 3]], "gone and back: worked out anew");
    }

    #[test]
    fn a_files_colour_goes_through_the_table() {
        let lit = Lighting::new(dmp([0.1; 3], vec![]), gamma_table(0.9));
        assert_eq!(lit.through_table([0.5; 3]), [118.0 / 255.0; 3]);
    }

    #[test]
    fn the_original_gamma_table_truncates() {
        let t = gamma_table(0.9);
        assert_eq!(t[128], 118);
        assert_eq!((t[0], t[255]), (0, 255));
        // The original's own list of T(0.1 .. 1.0)
        let want = [0.075, 0.165, 0.259, 0.361, 0.463, 0.565, 0.671, 0.780, 0.886, 1.0];
        for (k, w) in want.iter().enumerate() {
            let got = quantize((k + 1) as f32 / 10.0, &t);
            assert!((got - w).abs() < 0.005, "{k}: {got} vs {w}");
        }
        assert!(gamma_table(1.0).iter().enumerate().all(|(i, &v)| v as usize == i));
        let b = gamma_table(2.0);
        assert_eq!((b[0], b[255], b[64]), (0, 255, 127));
    }

    #[test]
    fn the_ambient_and_the_lights_go_through_the_table_at_load() {
        let t = gamma_table(0.9);
        let lit = Lighting::new(dmp([0.2; 3], vec![light(Kind::Point)]), t);
        assert_eq!(lit.ambient, [quantize(0.2, &t); 3]);
        assert_eq!(lit.lights_of(1)[0].diffuse, [quantize(1.0, &t), quantize(0.5, &t), 0.0]);
        // rm08's first light: 0.9294 comes out 235/255
        assert_eq!(quantize(237.0 / 255.0, &t), 235.0 / 255.0);
    }

    #[test]
    fn a_corner_is_the_sum_clamped_then_through_the_table_again() {
        // Ambient 0.2 and a light of 0.5 at 0.75 of its reach, at g = 0.9: T(.2 + T(.5) * .75)
        let t = gamma_table(0.9);
        let mut l = light(Kind::Point);
        l.diffuse = [0.5; 3];
        let lit = Lighting::new(dmp([0.2; 3], vec![l.clone()]), t);
        let got = lit.corner(&[&lit.lights_of(1)[0]], [0.0; 3], [0.0, 1.0, 0.0])[0];
        assert!((got - 0.511).abs() < 0.01, "{got}");
        // Over 1 it clamps before the table
        assert_eq!(quantize(3.0, &t), 1.0);
    }

    #[test]
    fn a_value_goes_into_the_table_at_its_nearest_step() {
        let same = gamma_table(1.0);
        // 100.6 steps of 255 is step 101, not 100
        assert_eq!(quantize(100.6 / 255.0, &same), 101.0 / 255.0);
        assert_eq!(quantize(100.4 / 255.0, &same), 100.0 / 255.0);
        // A 0.9 is step 229 (229.49...), which the table at 0.9 makes 226
        assert_eq!(quantize(0.9, &gamma_table(0.9)), 226.0 / 255.0);
    }

    #[test]
    fn a_baked_corner_starts_from_the_level_ambient_before_the_table() {
        // The table is applied to the sum once: an unlit corner is T(ambient), not T(T(ambient))
        let t = gamma_table(0.9);
        let lit = Lighting::new(dmp([0.15; 3], vec![]), t);
        assert_eq!(lit.corner(&[], [0.0; 3], [0.0, 1.0, 0.0]), [quantize(0.15, &t); 3]);
        // The lights still go through the table as they load
        let mut l = light(Kind::Directional);
        l.diffuse = [0.5; 3];
        let lit = Lighting::new(dmp([0.15; 3], vec![l.clone()]), t);
        let light = &lit.lights_of(1)[0];
        let want = quantize(0.15 + quantize(0.5, &t), &t);
        assert_eq!(lit.corner(&[light], [0.0; 3], [0.0, 1.0, 0.0])[0], want);
    }

    fn material(texture: &str, emissive: f32) -> crate::map::Material {
        let grey = crate::map::Color4f { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
        crate::map::Material {
            id: 0, filename: texture.into(), name: String::new(), opacity: 1.0, emissive_strength: emissive,
            address_mode: crate::map::TextureAddressMode::Wrap, ambient: grey.clone(), diffuse: grey.clone(), specular: grey,
            specular_level: 0.0, two_sided: false,
        }
    }

    #[test]
    fn a_glow_belongs_to_the_texture_and_every_material_using_it() {
        let glows = self_lit(&[
            material("lamp.bmp", 0.9),
            material("LAMP.BMP", 0.0),
            material("wall.bmp", 0.0),
            material("none", 1.0),
            material("null", 0.5),
            material("", 0.5),
            material("sign_none.bmp", 0.5),
            material("glass.bmp", 0.4),
            material("glass.bmp", 0.7),
        ]);
        assert_eq!(glows, vec![Some(0.9), Some(0.9), None, None, None, None, None, Some(0.7), Some(0.7)]);
    }

    #[test]
    fn bt02s_lanterns_are_their_glow_through_the_table_not_lit() {
        let (map, dmp_file) = (std::path::Path::new("data/map/bt02/bt02.map"), std::path::Path::new("data/map/bt02/bt02.dmp"));
        let (Ok(level), Ok(lights)) = (crate::map::read(map), crate::dmp::read(dmp_file)) else { return };
        let t = gamma_table(0.9);
        let lit = Lighting::new(lights, t);
        let baked = lit.bake(&level);
        let lantern = level.materials.materials.iter().position(|m| m.filename.eq_ignore_ascii_case("bt02_lampejapelu.bmp")).expect("the box lanterns' material");
        let mut corners = 0;
        for (o, object) in level.geometries.objects.iter().enumerate() {
            for (d, od) in object.object_datas.iter().enumerate() {
                if od.material as usize == lantern {
                    for face in &baked.colors[o][d] {
                        assert!(face.iter().all(|c| *c == [quantize(0.9, &t); 3]), "{}: {face:?}", object.name);
                        corners += 3;
                    }
                }
            }
        }
        assert!(corners > 0);
    }

    #[test]
    fn a_door_is_lit_where_it_stands_not_where_its_model_is() {
        // The demolitions area's doors share one leaf model, set in four places by their matrices
        let (map, dmp_file) = (std::path::Path::new("data/map/m00/demolitions_area.MAP"), std::path::Path::new("data/map/m00/demolitions_area.dmp"));
        let (Ok(level), Ok(lights)) = (crate::map::read(map), crate::dmp::read(dmp_file)) else { return };
        let lit = Lighting::new(lights, gamma_table(DEFAULT_GAMMA));
        let baked = lit.bake(&level);
        let doors = crate::door::doors(&level);
        assert_eq!(baked.doors.len(), doors.len());
        for (door, colors) in doors.iter().zip(&baked.doors) {
            let all: Vec<f32> = colors.iter().flatten().flatten().flatten().copied().collect();
            let mean = all.iter().sum::<f32>() / all.len() as f32;
            // Lit at its own place the leaf is well above the dark ambient (about 0.07 here) it had
            // when it was lit at its model's own origin
            assert!(mean > 0.25, "{}: {mean}", door.name);
        }
    }

    #[test]
    fn an_object_of_the_map_is_lit_where_its_record_puts_it_by_its_rooms_lamps() {
        let (map, dmp_file) = (std::path::Path::new("data/map/bt08/bt08.map"), std::path::Path::new("data/map/bt08/bt08.dmp"));
        let (Ok(level), Ok(lights)) = (crate::map::read(map), crate::dmp::read(dmp_file)) else { return };
        let lit = Lighting::new(lights, gamma_table(DEFAULT_GAMMA));
        let baked = lit.bake(&level);
        let objects = crate::mapobject::read(&level);
        assert_eq!(baked.objects.len(), objects.len());
        let k = objects.iter().position(|o| o.name.eq_ignore_ascii_case("108_dyn_ordi6")).unwrap();
        let object = &level.geometries.objects[objects[k].model.unwrap()];
        let od = &object.object_datas[0];
        let (v, t) = (od.faces.face_indices[0].0, od.faces.texture_indices[0].0);
        let p = &object.vertices[v as usize];
        let n = &od.texture_vertices.normals[t as usize];
        let (p, n) = stood(&objects[k].at, [p.x, p.y, p.z], unit([n.x, n.y, n.z]));
        let own: Vec<&Light> = lit.lights_of(108).iter().collect();
        assert_eq!(baked.objects[k][0][0][0][0], lit.corner(&own, p, n));
        assert!(!baked.objects[k][1].is_empty(), "its broken model is lit as well");
    }

    #[test]
    fn a_point_light_adds_no_cosine_factor() {
        let l = light(Kind::Point);
        let flat = level_light(&l, [0.0; 3], [0.0, 1.0, 0.0]);
        let slanted = level_light(&l, [0.0; 3], unit([0.5, 1.0, 0.0]));
        assert_eq!(flat, slanted);
        assert!((flat - 0.75).abs() < 1e-6);
        assert_eq!(level_light(&l, [0.0; 3], [0.0, -1.0, 0.0]), 0.0);
    }

    #[test]
    fn a_point_light_fades_to_nothing_at_its_range_and_needs_a_facing_surface() {
        let l = light(Kind::Point);
        let down = [0.0, 1.0, 0.0];
        assert!((level_light(&l, [0.0, 0.0, 0.0], down) - 0.75).abs() < 1e-6);
        assert_eq!(level_light(&l, [0.0, 0.0, 0.0], [0.0, -1.0, 0.0]), 0.0);
        assert_eq!(level_light(&l, [300.0, 0.0, 0.0], down), 0.0);
    }

    #[test]
    fn a_directional_light_follows_the_angle_of_the_surface() {
        let l = light(Kind::Directional);
        assert_eq!(level_light(&l, [0.0; 3], [0.0, 1.0, 0.0]), 1.0);
        assert_eq!(level_light(&l, [0.0; 3], [1.0, 0.0, 0.0]), 0.0);
    }

    #[test]
    fn a_spot_lights_only_inside_its_cone() {
        let l = light(Kind::Spot);
        assert!(level_light(&l, [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]) > 0.0);
        assert_eq!(level_light(&l, [90.0, 90.0, 0.0], [0.0, 1.0, 0.0]), 0.0);
    }

    #[test]
    fn a_characters_ambient_is_the_levels_and_each_of_its_lights_own() {
        let mut dim = light(Kind::Point);
        dim.diffuse = [0.1; 3];
        let mut bright = light(Kind::Point);
        bright.ambient = [0.2; 3];
        let mut sun = light(Kind::Directional);
        sun.ambient = [0.2; 3];
        let lit = lighting([0.1; 3], vec![dim.clone(), bright, dim, sun]);
        let c = lit.character(Some(1), [0.0, 80.0, 0.0]);
        assert_eq!(c.lights.len(), 2);
        assert!(c.lights.iter().all(|l| l.diffuse[0] == 1.0));
        // The level's and 0.2 from each light: no light's color is added to it
        assert!(c.ambient.iter().all(|&a| (a - (lit.ambient[0] + 0.4)).abs() < 1e-6), "{:?}", c.ambient);
        assert!(c.first_light.is_some());
    }

    #[test]
    fn a_fading_light_brings_its_ambient_in_with_it() {
        let mut l = light(Kind::Point);
        l.ambient = [0.2; 3];
        let lit = lighting([0.1; 3], vec![l]);
        lit.begin_frame(1.0 / 60.0, true);
        assert!(lit.character_keyed(3, Some(1), [3000.0, 80.0, 0.0]).lights.is_empty());
        lit.begin_frame(0.125, true);
        let c = lit.character_keyed(3, Some(1), [0.0, 80.0, 0.0]);
        // Half faded in: half its ambient
        assert!((c.ambient[0] - (lit.ambient[0] + 0.1)).abs() < 1e-5, "{:?}", c.ambient);
    }

    #[test]
    fn a_point_light_on_a_character_does_not_fade_with_distance() {
        let l = light(Kind::Point);
        let c = CharacterLight { ambient: [0.0; 3], lights: vec![l], tint: [0.0; 3], sum: [0.0; 3], dark: 1.0, muzzle: None, first_light: None, flat: false };
        // Near the edge of its range and straight under it, and slanted: the cosine alone
        let under = c.at([0.0, -95.0, 0.0], [0.0, 1.0, 0.0]);
        assert!((under[0] - 1.0).abs() < 1e-5 && (under[1] - 0.5).abs() < 1e-5, "{under:?}");
        let slant = c.at([0.0, 0.0, 0.0], unit([1.0, 1.0, 0.0]));
        assert!((slant[0] - 0.5f32.sqrt()).abs() < 1e-5, "{slant:?}");
        assert_eq!(c.at([0.0; 3], [0.0, -1.0, 0.0]), [0.0; 3]);
    }

    #[test]
    fn with_no_light_a_dim_ambient_is_doubled() {
        let lit = lighting([0.1; 3], vec![]);
        let c = lit.character(Some(1), [0.0; 3]);
        assert!(c.lights.is_empty());
        assert!((c.ambient[0] - 2.0 * lit.ambient[0]).abs() < 1e-6);
        let bright = lighting([0.3; 3], vec![]);
        assert_eq!(bright.character(None, [0.0; 3]).ambient, bright.ambient);
    }

    #[test]
    fn with_dynamic_lighting_off_a_character_is_flat_half_grey() {
        let lit = lighting([0.1; 3], vec![light(Kind::Point)]);
        lit.begin_frame(0.016, false);
        let c = lit.character_keyed(7, Some(1), [0.0, 80.0, 0.0]);
        assert!(c.lights.is_empty());
        // The foot shadows keep their lamp, and a flashing gun lights no one
        lit.begin_frame(0.016, true);
        let on = lit.character_keyed(7, Some(1), [0.0, 80.0, 0.0]);
        lit.begin_frame(0.016, false);
        assert!(c.first_light.is_some());
        assert_eq!(c.first_light, on.first_light);
        assert_eq!(lit.character(Some(1), [0.0, 80.0, 0.0]).first_light, on.first_light);
        assert_eq!(c.clone().with_muzzle([0.0, 0.0, 10.0]).at([0.0; 3], [0.0, 0.0, 1.0]), [0.5; 3]);
        assert_eq!((c.ambient, c.tint), ([0.5; 3], [0.5; 3]));
        assert_eq!(c.at([0.0; 3], [0.0, 1.0, 0.0]), [0.5; 3]);
    }

    #[test]
    fn a_new_light_fades_in_over_a_quarter_second() {
        let mut far = light(Kind::Point);
        far.position = [5000.0, 100.0, 0.0];
        let lit = lighting([0.3; 3], vec![light(Kind::Point), far]);
        // Standing out of reach of every light: none
        lit.begin_frame(1.0 / 60.0, true);
        assert!(lit.character_keyed(1, Some(1), [3000.0, 80.0, 0.0]).lights.is_empty());
        // Stepping under the first: it comes in at 4 a second
        let mut w = 0.0;
        for frame in 1..=16 {
            lit.begin_frame(1.0 / 60.0, true);
            let c = lit.character_keyed(1, Some(1), [0.0, 80.0, 0.0]);
            w = c.lights[0].diffuse[0] / lit.lights_of(1)[0].diffuse[0];
            if frame == 7 {
                assert!(w > 0.4 && w < 0.5, "{w}");
            }
        }
        assert!((w - 1.0).abs() < 1e-5, "{w}");
        // Drawn twice in one frame it steps once
        lit.begin_frame(0.1, true);
        lit.character_keyed(1, Some(1), [3000.0, 80.0, 0.0]);
        let a = lit.character_keyed(1, Some(1), [3000.0, 80.0, 0.0]).lights[0].diffuse[0];
        assert!((a / lit.lights_of(1)[0].diffuse[0] - 0.6).abs() < 1e-5);
    }

    #[test]
    fn a_room_change_swaps_lights_one_place_at_a_time_and_lifts_the_ambient_meanwhile() {
        let at = |x: f32, z: f32| {
            let mut l = light(Kind::Point);
            l.position = [x, 100.0, z];
            l.diffuse = [0.4; 3];
            l
        };
        let lit = lighting([0.0; 3], vec![at(0.0, 0.0), at(0.0, 50.0), at(5000.0, 0.0), at(5000.0, 50.0)]);
        let (here, there) = ([0.0, 80.0, 0.0], [5000.0, 80.0, 0.0]);
        lit.begin_frame(1.0 / 16.0, true);
        let c = lit.character_keyed(5, Some(1), here);
        assert_eq!(c.lights.len(), 2);
        assert!(c.lights.iter().all(|l| l.position[0] == 0.0 && (l.diffuse[0] - 0.4).abs() < 1e-6));
        let base = lit.ambient[0];
        // A quarter of a light per frame. The old lights fade out first, each carrying a quarter of
        // its own and the first new light's colors; the new lights wait for their places
        for (frame, weight, lift) in [(1, 0.75, 0.05), (2, 0.5, 0.1), (3, 0.25, 0.15)] {
            lit.begin_frame(1.0 / 16.0, true);
            let c = lit.character_keyed(5, Some(1), there);
            assert_eq!(c.lights.len(), 2, "frame {frame}");
            assert!(c.lights.iter().all(|l| l.position[0] == 0.0 && (l.diffuse[0] - 0.4 * weight).abs() < 1e-6), "frame {frame}: {:?}", c.lights);
            assert!((c.ambient[0] - (base + lift)).abs() < 1e-6, "frame {frame}: {:?}", c.ambient);
        }
        // Then the new lights take the places, carrying the same colors as they come in
        for (frame, weight, lift) in [(4, 0.0, 0.2), (5, 0.25, 0.15), (8, 1.0, 0.0)] {
            while lit.frame.get() < frame + 1 {
                lit.begin_frame(1.0 / 16.0, true);
                lit.character_keyed(5, Some(1), there);
            }
            let c = lit.character_keyed(5, Some(1), there);
            assert_eq!(c.lights.len(), 2, "frame {frame}");
            assert!(c.lights.iter().all(|l| l.position[0] == 5000.0 && (l.diffuse[0] - 0.4 * weight).abs() < 1e-6), "frame {frame}: {:?}", c.lights);
            assert!((c.ambient[0] - (base + lift)).abs() < 1e-6, "frame {frame}: {:?}", c.ambient);
        }
    }

    #[test]
    fn a_new_character_takes_its_lights_at_once() {
        let lit = lighting([0.3; 3], vec![light(Kind::Point)]);
        lit.begin_frame(1.0 / 60.0, true);
        let c = lit.character_keyed(9, Some(1), [0.0, 80.0, 0.0]);
        assert_eq!(c.lights[0].diffuse[0], lit.lights_of(1)[0].diffuse[0]);
    }

    #[test]
    fn a_muzzle_light_adds_the_cosine_of_its_angle_and_clamps() {
        let still = CharacterLight { ambient: [0.2; 3], lights: vec![], tint: [0.2; 3], sum: [0.2; 3], dark: 1.0, muzzle: None, first_light: None, flat: false };
        let lit = still.clone().with_muzzle([0.0, 0.0, 10.0]);
        let o = [0.0; 3];
        assert_eq!(still.at(o, [0.0, 0.0, 1.0]), [0.2; 3]);
        assert!((lit.at(o, [0.0, 0.0, 1.0])[0] - 1.0).abs() < 1e-6);
        let slant = [0.6, 0.0, 0.8];
        assert!((lit.at(o, slant)[1] - 1.0).abs() < 1e-6);
        let dim = CharacterLight { ambient: [0.0; 3], ..lit.clone() };
        assert!((dim.at(o, slant)[0] - 0.8).abs() < 1e-6);
        assert_eq!(dim.at(o, [0.0, 0.0, -1.0]), [0.0; 3]);
    }

    #[test]
    fn corners_are_lit_by_their_own_normals_turned_with_their_bones() {
        let part = Part {
            material: String::new(),
            triangles: vec![[0, 1, 2]],
            corner_uvs: vec![[[0.0; 2]; 3]],
            corner_normals: vec![[[0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [1.0, 0.0, 0.0]]],
            blend: false,
        };
        let model = Crp { name: String::new(), vertices: vec![[0.0; 3]; 3], parts: vec![part], groups: vec![] };
        let lit = CharacterLight { ambient: [0.0; 3], lights: vec![light(Kind::Directional)], tint: [0.0; 3], sum: [0.0; 3], dark: 1.0, muzzle: None, first_light: None, flat: false };
        let verts = [[0.0; 3]; 3];
        let mut out = Vec::new();
        // The light shines down, so only the corner facing up is lit
        lit.corner_colors(&model, &verts, &[], &mut out);
        assert_eq!(out.len(), 9);
        assert_eq!(&out[0..3], &[1.0, 0.5, 0.0]);
        assert_eq!(&out[3..9], &[0.0; 6]);
        // Turned half a circle about Z, up faces down and down faces up
        let turned = [[0.0, 0.0, 1.0, 0.0]; 3];
        lit.corner_colors(&model, &verts, &turned, &mut out);
        assert!(out[0..3].iter().all(|c| c.abs() < 1e-5));
        assert!((out[3] - 1.0).abs() < 1e-5 && (out[4] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn in_a_dark_view_a_mans_lights_are_cut_at_full_after_the_dark_not_before() {
        let lit = lighting([0.0; 3], vec![]);
        let two: Vec<(Light, f32)> = vec![(light(Kind::Directional), 2.0); 2];
        let full = lit.assemble(two.clone(), [0.0; 3], [0.0; 3], None);
        let up = [0.0, 1.0, 0.0];
        // Red sums to 4 and green to 2: at half, both still past or at full
        assert_eq!(full.at([0.0; 3], up), [1.0, 1.0, 0.0]);
        let dim = full.clone().darkened(0.25);
        assert_eq!(dim.at([0.0; 3], up), [1.0, 0.5, 0.0]);
        assert_eq!(full.clone().darkened(1.0), full);
        let flat = lit.unlit(None).darkened(0.5);
        assert_eq!((flat.at([0.0; 3], up), flat.tint), ([0.25; 3], [0.25; 3]));
        // The flashing gun's light is a light too
        let flashed = lit.unlit(None).darkened(0.5);
        assert_eq!(flashed.flash_tint(), [0.5; 3]);
        assert_eq!(flashed.with_muzzle([0.0, 100.0, 0.0]).tint, [0.25; 3]);
    }
}
