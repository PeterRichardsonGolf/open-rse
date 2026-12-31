//! Doors that open and close.
//!
//! A MAP lists each door twice: as a dynamic object (`RepeatableTouchplate`, with the
//! transform that places it, how it moves and its sounds) and as a small slab in the geometry
//! list, in the door's own space. The slab is the door leaf: a swinging door extends along
//! its local +z from the hinge at the origin. Many doors share one model, each with its own
//! transform.
//!
//! After the animation type, a door's record holds five numbers: a speed, an amount, and a
//! direction (x, y, z). The map reader names them `direction.x`, `direction.y`, then
//! `direction.z`, `distance` and `velocity`.
//! - `oneTimeRotation`: the amount is the angle the door turns, in radians, and its sign picks
//!   the way; the speed is twice that, which makes every door take half a second. The
//!   direction is the axis it turns about, straight up or down for every door shipped. The
//!   hinge is the leaf's local axis that points up in the world. That is Y for most doors, but
//!   25 doors (rm05, rm06, rm08, rm10, rm12, rm17) have their model turned on its side, with X
//!   up, and the leaf then extends along local -z from a hinge on X.
//! - `oneTimeTranslation`: the door slides by the amount, at the speed in units a second (150
//!   for 115 units, about 0.77 s), along the direction, which is in the world and not turned
//!   with the door's model. rm02's doors slide along their own width (local x), BT02's shoji
//!   panels in room 415 along local z, and cl16's blast doors rise straight up.

use crate::level::Level;
use crate::map::{self, DynamicObjectKind, Map};

/// Bit of a door record's flags that marks an automatic door driven by touchplates
pub const AUTO_FLAG: u32 = 0x4;
/// Bit of a door record's flags that starts the door locked
pub const LOCKED_FLAG: u32 = 0x8;
/// Base seconds to pick a locked door (for Electronics 100 without a lockpick kit)
pub const PICK_SECONDS: f32 = 4.0;

/// Seconds to pick a locked door for `electronics` skill (out of 100) and whether a lockpick kit
/// is carried (in hand or not): `4.0 * 100 / electronics`, halved when carrying a lockpick kit
pub fn pick_seconds(electronics: f32, has_kit: bool) -> f32 {
    let base = PICK_SECONDS * 100.0 / electronics.max(1.0);
    if has_kit { base * 0.5 } else { base }
}

/// What a door makes when its record's sound is "NONE", and what it makes on use when locked and
/// when its lock is picked (the record holds no locked sound; the open and close names are its two)
pub const OPEN_SOUND: &str = "E_DWODOP.wav";
pub const CLOSE_SOUND: &str = "E_DWODCL.wav";
pub const LOCKED_SOUND: &str = "E_DLCKW.wav";
pub const UNLOCK_SOUND: &str = "E_DLCKDB.wav";

/// The sound a door's record names for opening (`opening`) or closing, with "NONE" the wooden
/// door's; None for a sound that is empty
pub fn sound_named(name: &str, opening: bool) -> Option<String> {
    sound_named_for(name, opening, false)
}

/// The sound a door's record names for opening (`opening`) or closing: "NONE" stays silent for
/// automatic doors (`auto`), and falls back to the wooden door's sound for manual doors
pub fn sound_named_for(name: &str, opening: bool, auto: bool) -> Option<String> {
    if name.is_empty() {
        None
    } else if name.eq_ignore_ascii_case("none") {
        (!auto).then(|| if opening { OPEN_SOUND } else { CLOSE_SOUND }.to_string())
    } else {
        Some(name.to_string())
    }
}

type V3 = [f32; 3];

/// `v` turned `angle` radians about the unit `axis` (right-handed, as the swing is)
fn turned(v: V3, axis: V3, angle: f32) -> V3 {
    // A record with no axis turns nothing
    if axis == [0.0; 3] {
        return v;
    }
    let (s, c) = angle.sin_cos();
    let d = axis[0] * v[0] + axis[1] * v[1] + axis[2] * v[2];
    let x = [axis[1] * v[2] - axis[2] * v[1], axis[2] * v[0] - axis[0] * v[2], axis[0] * v[1] - axis[1] * v[0]];
    std::array::from_fn(|i| v[i] * c + x[i] * s + axis[i] * d * (1.0 - c))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    /// Turns about the hinge (the door's local axis that points up in the world, see
    /// `Door::hinge`) by this angle in radians, signed
    Swing { angle: f32 },
    /// Slides along this unit direction, in the world, by this distance
    Slide { dir: V3, distance: f32 },
    /// Turns about this unit axis, in the world, through the leaf's own origin, by `amount`
    /// radians (signed) when fully open: the oscillating rotation
    Spin { axis: V3, amount: f32 },
    /// Turns about this unit axis, in the world, through the leaf's own origin, by the angle the
    /// state keeps (`DoorState::open` is then radians, not a share): the looping rotation
    Loop { axis: V3 },
}

/// A full turn as the original's looping rotation wraps it
pub const TURN: f32 = 6.2831855;

/// The animation type a record's word names (the original's compares are exact and case-sensitive:
/// any other word, "none" and "NONE" too, is no type and never moves)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimType {
    None,
    OneTimeRotation,
    OneTimeTranslation,
    OscilateRotation,
    OscilateTranslation,
    LoopRotation,
}

impl AnimType {
    pub fn of(word: &str) -> AnimType {
        match word {
            "oneTimeRotation" => AnimType::OneTimeRotation,
            "oneTimeTranslation" => AnimType::OneTimeTranslation,
            "oscilateRotation" => AnimType::OscilateRotation,
            "oscilateTranslation" => AnimType::OscilateTranslation,
            "loopRotation" => AnimType::LoopRotation,
            _ => AnimType::None,
        }
    }
}

/// What a door or animated object keeps doing after it starts
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeat {
    /// Goes once from 0 to its amount and stops there (an animated object of the one-time types;
    /// a door of those types has no `Anim`)
    Once,
    /// Swings or slides between 0 and its amount for ever, turning round at each end
    Oscillate,
    /// Turns round and round
    Loop,
}

/// The animations a door record or an animated object has beyond a plain door's: the repeating
/// types (3, 4 and 5) and, for an animated object only, the one-time types (1 and 2)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anim {
    pub repeat: Repeat,
    /// The record's speed: units a second, or radians a second
    pub speed: f32,
    /// The record's amount: how far it goes (a looping rotation has no use for it but one test)
    pub amount: f32,
    /// An animated object (the record's section 15) and not a door: it starts going forward, a
    /// toggle (a plate, never a use) starts and stops it and keeps its direction, and nothing
    /// blocks it; a door starts going back, and a toggle reverses it and never stops it
    pub object: bool,
    /// The record's flag word has bit 0x2: it is moving from the start of the mission
    pub at_start: bool,
}

/// Bit of a record's flags that has the object moving from the start
pub const MOVING_FLAG: u32 = 0x2;

/// What a door's leaf is to a ray (a bullet, a grenade's flight, a terrorist's eye line): its
/// record's 3D collision type
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RayBody {
    /// "box": the leaf stops rays whatever its texture says
    Box,
    /// "polygon": each face of the leaf, which lets through what its texture lets through
    /// (`gunpass`, `grenadepass` in the texture properties)
    Polygon,
    /// Anything else ("none"): no body for rays at all; bullets and sight go through
    None,
}

impl RayBody {
    /// The kind a door record's 3D collision type names
    pub fn of(collision_type_3d: &str) -> Self {
        match collision_type_3d.to_ascii_lowercase().as_str() {
            "box" => RayBody::Box,
            "polygon" => RayBody::Polygon,
            _ => RayBody::None,
        }
    }
}

/// How hard a door's leaf is for a bullet to go through, by its record's penetration type, as the
/// original game gives it: thin hollow wood the least, thick solid metal the most, any other type
/// (and "NONE") nothing. A bullet goes through when its energy is more than this times its
/// ammunition's door number (`gfcm::Ammo::penetration`). The names are matched in any case (the
/// game's levels spell them one way; whether the original minds the case is not known).
pub fn resistance(penetration_type: &str) -> f32 {
    match penetration_type.to_ascii_lowercase().as_str() {
        "hollowthinwood" => 300.0,
        "solidthinwood" => 400.0,
        "hollowthickwood" => 325.0,
        "solidthickwood" => 500.0,
        "hollowthinmetal" => 400.0,
        "solidthinmetal" => 700.0,
        "hollowthickmetal" => 800.0,
        "solidthickmetal" => 1000.0,
        _ => 0.0,
    }
}

/// What a bullet with `energy` left where it strikes a leaf of `resistance` keeps going on through
/// it, for ammunition whose door number is `factor`: none when the door stops it. The energy is
/// what the bullet has after the distance it flew (`gfcm::Gunfire::energy_from`).
pub fn pierces(energy: f32, resistance: f32, factor: f32) -> Option<f32> {
    let left = energy - resistance * factor;
    (left > 0.0).then_some(left)
}

#[derive(Clone, Debug)]
pub struct Door {
    /// This door's own name, like "212_doorknobinterior03"
    pub name: String,
    /// The object in the geometry list that is the door leaf
    pub model: String,
    /// Where that object is in the geometry list
    pub model_index: usize,
    /// Where the leaf's origin is when the door is closed, and its local axes in the world
    pub origin: V3,
    pub axes: [V3; 3],
    pub motion: Motion,
    /// How long it takes to open or close
    pub seconds: f32,
    pub open_sound: String,
    pub close_sound: String,
    /// The portal in the doorway, if one lines up with the leaf, and the rooms it joins
    pub portal: Option<usize>,
    pub rooms: Vec<u32>,
    /// The middle of the leaf in the door's own space
    pub center_local: V3,
    /// The local axis across the leaf's thickness. Ours: taken as its model's thinnest side (how the
    /// original finds a leaf's face, if it needs one, is not known)
    pub thin_axis: usize,
    /// What the leaf is to rays (its record's 3D collision type)
    pub ray_body: RayBody,
    /// How hard the leaf is to shoot through (its record's penetration type, see `resistance`)
    pub resistance: f32,
    /// The objects the record names to move with the leaf (a glass door's glass), as indices into
    /// the geometry list
    pub attachments: Vec<usize>,
    /// Whether the map's door record carries the locked flag (0x8)
    pub start_locked: bool,
    /// Whether the map's door record carries the automatic-door flag (0x4)
    pub auto: bool,
    /// Set for the repeating types: oscillating (3, 4) or looping (5). None for a one-time door.
    pub anim: Option<Anim>,
    /// The sound an animated object plays looping at its place from the start of the mission (the
    /// record's fourth sound name, when it is not "NONE"); empty for none, and for every door
    pub loop_sound: String,
    /// What the level's model and record say of the leaf
    pub leaf: std::sync::Arc<Leaf>,
}

/// What the level's model and record say of a door's leaf, read with the door
#[derive(Clone, Debug, Default)]
pub struct Leaf {
    /// The model's faces in the door's own space, with the material of each
    pub triangles: Vec<([V3; 3], usize)>,
    /// The box round the model in the door's own space
    pub bounds: (V3, V3),
    /// The box round its small fittings (see `knob`)
    pub knob: Option<(V3, V3)>,
    pub breaking: Breaking,
    /// A swinging door whose record's axis points down
    pub turned_down: bool,
    /// The keys of a later game's door, which it goes by in place of `Door::motion`; none for Rogue Spear's and
    /// Black Ops' doors
    pub track: Option<Track>,
}

/// The clip of a later game's door: whole poses in the world, at times given as shares of the clip's time
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    /// Where the leaf's origin is
    pub places: Vec<(f32, V3)>,
    /// How the leaf is turned from the model's own axes: unit quaternions x, y, z, w in the engine's axes
    pub turns: Vec<(f32, [f32; 4])>,
    /// The sound it makes coming to rest; empty for none
    pub rest_sound: String,
}

/// The two keys round `share` of a track's time, and how far it is from the first to the second; none with no keys.
/// Before the first key and after the last, that key
fn around<T: Copy>(keys: &[(f32, T)], share: f32) -> Option<(T, T, f32)> {
    let next = keys.iter().position(|k| k.0 >= share).unwrap_or(keys.len().checked_sub(1)?);
    let (a, b) = (keys[next.saturating_sub(1)], keys[next]);
    let span = b.0 - a.0;
    Some((a.1, b.1, if span > 0.0 { ((share - a.0) / span).clamp(0.0, 1.0) } else { 1.0 }))
}

/// The turn `by` of the way from the unit quaternion `a` to `b`, the shorter way round
fn slerp(a: [f32; 4], mut b: [f32; 4], by: f32) -> [f32; 4] {
    let mut dot: f32 = a.iter().zip(b).map(|(a, b)| a * b).sum();
    if dot < 0.0 {
        (b, dot) = (b.map(|x| -x), -dot);
    }
    let angle = dot.min(1.0).acos();
    let (from, to) = if angle > 1e-4 { (((1.0 - by) * angle).sin() / angle.sin(), (by * angle).sin() / angle.sin()) } else { (1.0 - by, by) };
    let q: [f32; 4] = std::array::from_fn(|i| a[i] * from + b[i] * to);
    let size = q.iter().map(|x| x * x).sum::<f32>().sqrt().max(f32::MIN_POSITIVE);
    q.map(|x| x / size)
}

impl Track {
    /// The leaf's axes and origin `share` of the way through the clip; `axes` and `origin` where the clip has no key
    /// of the kind
    pub fn pose(&self, share: f32, axes: [V3; 3], origin: V3) -> ([V3; 3], V3) {
        let origin = around(&self.places, share).map_or(origin, |(a, b, by)| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * by));
        let axes = around(&self.turns, share).map_or(axes, |(a, b, by)| {
            let [x, y, z, w] = slerp(a, b, by);
            [
                [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w)],
                [2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w)],
                [2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y)],
            ]
        });
        (axes, origin)
    }
}

impl Door {
    /// Whether this is an automatic leaf, such as RM15's `420_adoorsealed03`, which starts shut.
    /// Recordings of versions 61 and 62 kept it shut; from version 63 it opens as any door does
    pub fn sealed(&self) -> bool {
        self.name.to_ascii_lowercase().contains("adoorsealed")
    }

    /// Which local axis (0 for X, 1 for Y) is the hinge of a swinging door: the one that
    /// points up in the world
    pub fn hinge(&self) -> usize {
        if self.axes[0][1].abs() > self.axes[1][1].abs() { 0 } else { 1 }
    }

    /// The leaf's face direction in the world with the door closed: across its thickness. A swinging
    /// leaf spans its hinge and local z, so it faces along the other of x and y. A sliding one, ours:
    /// across its model's thinnest side (`thin_axis`); the original's rule is not known.
    pub fn normal(&self) -> V3 {
        match self.motion {
            Motion::Slide { .. } | Motion::Spin { .. } | Motion::Loop { .. } => self.axes[self.thin_axis],
            Motion::Swing { .. } => self.axes[1 - self.hinge()],
        }
    }

    /// The local axis the leaf runs along, across its doorway: a swinging leaf's local z, out from
    /// its hinge. A sliding leaf, ours: the side of its model that is neither up nor its thickness
    /// (`thin_axis`); the original's rule is not known.
    pub fn run_axis(&self) -> usize {
        match self.motion {
            Motion::Swing { .. } => 2,
            Motion::Slide { .. } | Motion::Spin { .. } | Motion::Loop { .. } => {
                let up = (0..3).max_by(|&a, &b| self.axes[a][1].abs().total_cmp(&self.axes[b][1].abs())).unwrap_or(1);
                (0..3).find(|&k| k != up && k != self.thin_axis).unwrap_or(0)
            }
        }
    }

    /// Where the leaf, `open` of the way, has taken a point that is at `p` in the world with the door shut: for what the leaf
    /// carries and the level lists where it stands, such as a glass door's pane
    pub fn carry(&self, p: V3, open: f32) -> V3 {
        let from = [0, 1, 2].map(|k| p[k] - self.origin[k]);
        let own = self.axes.map(|a| {
            let size = a[0] * a[0] + a[1] * a[1] + a[2] * a[2];
            (from[0] * a[0] + from[1] * a[1] + from[2] * a[2]) / size.max(f32::MIN_POSITIVE)
        });
        self.place(own, open)
    }

    /// A point of the door's own space in the world, with the door `open` of the way (0 to 1)
    pub fn place(&self, p: V3, open: f32) -> V3 {
        if let Some(track) = &self.leaf.track {
            let ([ax, ay, az], origin) = track.pose(open, self.axes, self.origin);
            return std::array::from_fn(|i| origin[i] + ax[i] * p[0] + ay[i] * p[1] + az[i] * p[2]);
        }
        let (mut x, mut y, mut z) = (p[0], p[1], p[2]);
        let mut shift = [0.0; 3];
        match self.motion {
            Motion::Swing { angle } => {
                let (s, c) = (angle * open).sin_cos();
                if self.hinge() == 0 {
                    (y, z) = (y * c - z * s, y * s + z * c);
                } else {
                    (x, z) = (x * c + z * s, -x * s + z * c);
                }
            }
            Motion::Slide { dir, distance } => {
                shift = [dir[0] * distance * open, dir[1] * distance * open, dir[2] * distance * open];
            }
            Motion::Spin { .. } | Motion::Loop { .. } => {}
        }
        let [ax, ay, az] = self.axes;
        let mut at: V3 = std::array::from_fn(|i| ax[i] * x + ay[i] * y + az[i] * z);
        match self.motion {
            Motion::Spin { axis, amount } => at = turned(at, axis, amount * open),
            Motion::Loop { axis } => at = turned(at, axis, open),
            _ => {}
        }
        std::array::from_fn(|i| self.origin[i] + at[i] + shift[i])
    }

    /// A swinging door turns the other way from now on
    pub fn turn_back(&mut self) {
        if let Motion::Swing { angle } = &mut self.motion {
            *angle = -*angle;
        }
    }

    /// The point of the door's own space that `place` puts at `p` in the world with the door
    /// `open` of the way: what sticks to the leaf is kept there, and moves with it
    pub fn unplace(&self, p: V3, open: f32) -> V3 {
        if let Some(track) = &self.leaf.track {
            let (axes, origin) = track.pose(open, self.axes, self.origin);
            let from: V3 = std::array::from_fn(|i| p[i] - origin[i]);
            return axes.map(|a| from[0] * a[0] + from[1] * a[1] + from[2] * a[2]);
        }
        let shift = match self.motion {
            Motion::Slide { dir, distance } => [dir[0] * distance * open, dir[1] * distance * open, dir[2] * distance * open],
            Motion::Swing { .. } | Motion::Spin { .. } | Motion::Loop { .. } => [0.0; 3],
        };
        let mut q: V3 = std::array::from_fn(|i| p[i] - self.origin[i] - shift[i]);
        match self.motion {
            Motion::Spin { axis, amount } => q = turned(q, axis, -amount * open),
            Motion::Loop { axis } => q = turned(q, axis, -open),
            _ => {}
        }
        let along = |a: V3| (q[0] * a[0] + q[1] * a[1] + q[2] * a[2]) / (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).max(1e-9);
        let [ax, ay, az] = self.axes;
        let (mut x, mut y, mut z) = (along(ax), along(ay), along(az));
        if let Motion::Swing { angle } = self.motion {
            // The turn backwards
            let (s, c) = (angle * open).sin_cos();
            if self.hinge() == 0 {
                (y, z) = (y * c + z * s, -y * s + z * c);
            } else {
                (x, z) = (x * c - z * s, x * s + z * c);
            }
        }
        [x, y, z]
    }

    /// The middle of the leaf in the world, with the door `open` this far
    pub fn center(&self, open: f32) -> V3 {
        self.place(self.center_local, open)
    }

    /// The 4x4 column-major matrix that does `place`, for OpenGL
    pub fn matrix(&self, open: f32) -> [f32; 16] {
        let o = self.place([0.0; 3], open);
        let column = |p: V3| -> [f32; 3] {
            let q = self.place(p, open);
            [q[0] - o[0], q[1] - o[1], q[2] - o[2]]
        };
        let (x, y, z) = (column([1.0, 0.0, 0.0]), column([0.0, 1.0, 0.0]), column([0.0, 0.0, 1.0]));
        [x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, o[0], o[1], o[2], 1.0]
    }
}

/// Whether a door record's animation type gives the door a motion (`doors` makes no door of any other)
pub fn moves_by(animation_type: &str) -> bool {
    AnimType::of(animation_type) != AnimType::None
}

/// What a leaf is made of, for a hand frag's blast (`Sim::frag_doors`; par+: handling)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeafStuff {
    Metal,
    Wood,
}

/// What said so: the surface file's code for the leaf's picture, the picture's name, or neither
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StuffFrom {
    Code,
    Name,
    Neither,
}

/// The codes of the surface files that are metal, the thin, thick, wet and steel kinds too
const METAL_CODES: [&str; 5] = ["met", "thn", "thk", "mwt", "ste"];

/// What a leaf whose picture is `picture`, of the surface `code`, is made of: by the code, else by the name where the
/// surface file gives the picture none; wood where neither says metal or wood
pub fn leaf_stuff_of(code: Option<u32>, picture: Option<&str>) -> (LeafStuff, StuffFrom) {
    let is = |name: &str| code.is_some() && code == crate::stp::material(name);
    if METAL_CODES.iter().any(|c| is(c)) {
        return (LeafStuff::Metal, StuffFrom::Code);
    }
    if is("wod") {
        return (LeafStuff::Wood, StuffFrom::Code);
    }
    match picture.filter(|_| code.is_none()).map(crate::impact::Surface::classify) {
        Some(crate::impact::Surface::Metal) => (LeafStuff::Metal, StuffFrom::Name),
        Some(crate::impact::Surface::Wood) => (LeafStuff::Wood, StuffFrom::Name),
        _ => (LeafStuff::Wood, StuffFrom::Neither),
    }
}

/// The material of a leaf's largest faces: the one that covers most of it
pub fn main_material(leaf: &Leaf) -> Option<usize> {
    let mut areas: std::collections::BTreeMap<usize, f32> = Default::default();
    for &([a, b, c], material) in &leaf.triangles {
        let (u, v): (V3, V3) = (std::array::from_fn(|k| b[k] - a[k]), std::array::from_fn(|k| c[k] - a[k]));
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        *areas.entry(material).or_default() += n.iter().map(|x| x * x).sum::<f32>().sqrt();
    }
    areas.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|m| m.0)
}

/// Every door in the level
pub fn doors(level: &dyn Level) -> Vec<Door> {
    level.doors()
}

/// The swinging doors of `doors` whose record's axis points down
pub fn turned_down(level: &dyn Level) -> Vec<usize> {
    level.doors().iter().enumerate().filter(|(_, d)| d.leaf.turned_down).map(|(i, _)| i).collect()
}

/// Puts `door`, its leaf's middle and thickness known, in the portal its shut leaf stands in: its middle near the
/// opening's. A pair of leaves sharing a doorway is matched by `pair_leaves`, by the opening this gives: the one the
/// leaf stands in, its middle off the opening's or not. A repeating animation is no doorway's leaf: it fills no
/// portal, shut or open
pub(crate) fn doorway(portals: &[map::Portal], door: &mut Door) -> Option<usize> {
    if door.anim.is_some() {
        return None;
    }
    let center = door.center(0.0);
    let middle = |p: &map::Portal| {
        let n = p.coordinates.len().max(1) as f32;
        [
            p.coordinates.iter().map(|v| v.x).sum::<f32>() / n,
            p.coordinates.iter().map(|v| v.y).sum::<f32>() / n,
            p.coordinates.iter().map(|v| v.z).sum::<f32>() / n,
        ]
    };
    let dist = |c: V3| ((c[0] - center[0]).powi(2) + (c[1] - center[1]).powi(2) + (c[2] - center[2]).powi(2)).sqrt();
    let nearest = portals.iter().enumerate().map(|(i, p)| (i, dist(middle(p)))).min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((i, _)) = nearest.filter(|&(_, d)| d <= PORTAL_MATCH) {
        door.portal = Some(i);
        door.rooms = vec![portals[i].room, portals[i].opposite_room];
    }
    portals.iter().enumerate()
        .filter(|(_, p)| in_opening(&p.coordinates.iter().map(|v| [v.x, v.y, v.z]).collect::<Vec<V3>>(), center))
        .map(|(i, p)| (i, dist(middle(p))))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// A pair of leaves that share a doorway (cl01's balcony doors) each fill half of it, their middles off the
/// opening's: two or more leaves standing in the same opening are in it. A single leaf in a wide opening is not
/// taken for its door. `openings` is what `doorway` gave for each.
pub(crate) fn pair_leaves(portals: &[map::Portal], doors: &mut [Door], openings: &[Option<usize>]) {
    let unmatched: Vec<Option<usize>> = doors.iter().zip(openings).map(|(d, o)| o.filter(|_| d.portal.is_none())).collect();
    for k in 0..doors.len() {
        let Some(i) = unmatched[k] else { continue };
        if unmatched.iter().filter(|&&o| o == Some(i)).count() >= 2 {
            doors[k].portal = Some(i);
            doors[k].rooms = vec![portals[i].room, portals[i].opposite_room];
        }
    }
}

/// What a model's faces and vertices say of a leaf, for a level that keeps the rest itself
pub(crate) fn model_leaf(object: &map::Object) -> Leaf {
    read_leaf(object)
}

/// The middle of a leaf's model and the local axis across its thinnest side
pub(crate) fn middle_and_thin(leaf: &Leaf) -> (V3, usize) {
    leaf_center(leaf.bounds)
}

/// The doors of a `.map`
pub(crate) fn read_doors(level: &Map) -> Vec<Door> {
    let mut out: Vec<Door> = Vec::new();
    // For each door, the opening its closed leaf stands in, if any
    let mut openings: Vec<Option<usize>> = Vec::new();
    for d in &level.dynamic_objects.dynamic_objects {
        // A door (section 16), or an animated object (section 15) of any type, which has no open or close sounds
        let (common, names, animation_type, direction, distance, velocity, name2, name3, object) = match &d.kind {
            DynamicObjectKind::RepeatableTouchplate { common, names, animation_type, direction, distance, velocity, name2, name3, .. } => (common, names, animation_type, direction, distance, velocity, name2.clone(), name3.clone(), false),
            DynamicObjectKind::Animation { common, names, animation_type, direction, distance, velocity, .. }
                if AnimType::of(animation_type) != AnimType::None =>
                (common, names, animation_type, direction, distance, velocity, String::new(), String::new(), true),
            _ => continue,
        };
        let Some(model_index) = level.geometries.objects.iter().position(|o| o.name.eq_ignore_ascii_case(&d.name)) else { continue };
        let tm = &d.tm;
        let axes = [
            [tm.x_axis.x, tm.x_axis.y, tm.x_axis.z],
            [tm.y_axis.x, tm.y_axis.y, tm.y_axis.z],
            [tm.z_axis.x, tm.z_axis.y, tm.z_axis.z],
        ];
        let origin = [tm.position.x, tm.position.y, tm.position.z];
        // The record's last three numbers, made a unit vector (none if it has no length)
        let way = [direction.z, *distance, *velocity];
        let len = (way[0] * way[0] + way[1] * way[1] + way[2] * way[2]).sqrt();
        let unit = if len > 1e-6 { [way[0] / len, way[1] / len, way[2] / len] } else { [0.0; 3] };
        let (speed, amount) = (direction.x, direction.y);
        let mut anim = None;

        let (motion, seconds) = match AnimType::of(animation_type) {
            // A one-time object goes once, 0 to its amount, about its world axis or along its
            // world direction, as the repeating ones; a one-time door swings about its hinge
            kind @ (AnimType::OneTimeRotation | AnimType::OneTimeTranslation) if object => {
                anim = Some(Anim { repeat: Repeat::Once, speed, amount, object, at_start: common.unknown1 & MOVING_FLAG != 0 });
                let seconds = if speed > 0.0 { amount.abs() / speed } else { 0.0 };
                if kind == AnimType::OneTimeRotation {
                    (Motion::Spin { axis: unit, amount }, seconds)
                } else {
                    (Motion::Slide { dir: unit, distance: amount }, seconds)
                }
            }
            AnimType::OneTimeRotation => {
                let angle = direction.y;
                let speed = direction.x.abs();
                (Motion::Swing { angle }, if speed > 1e-3 { angle.abs() / speed } else { 0.5 })
            }
            AnimType::OneTimeTranslation => {
                // The direction is in the world; a record with none does not move
                let amount = direction.y;
                let speed = direction.x.abs();
                (Motion::Slide { dir: unit, distance: amount }, if speed > 1e-3 { amount.abs() / speed } else { 0.8 })
            }
            kind @ (AnimType::OscilateRotation | AnimType::OscilateTranslation | AnimType::LoopRotation) => {
                let repeat = if kind == AnimType::LoopRotation { Repeat::Loop } else { Repeat::Oscillate };
                anim = Some(Anim { repeat, speed, amount, object, at_start: common.unknown1 & MOVING_FLAG != 0 });
                let seconds = if speed > 0.0 { amount.abs() / speed } else { 0.0 };
                match kind {
                    AnimType::OscilateRotation => (Motion::Spin { axis: unit, amount }, seconds),
                    AnimType::OscilateTranslation => (Motion::Slide { dir: unit, distance: amount }, seconds),
                    _ => (Motion::Loop { axis: unit }, 0.0),
                }
            }
            // Any other word matches no type: the record never moves, and no door is made of it
            AnimType::None => continue,
        };

        let mut door = Door {
            name: d.section_name.clone(),
            model: d.name.clone(),
            model_index,
            origin,
            axes,
            motion,
            seconds,
            open_sound: name2,
            close_sound: name3,
            portal: None,
            rooms: map::object_room(&d.section_name).into_iter().collect(),
            center_local: [0.0; 3],
            thin_axis: 2,
            ray_body: RayBody::of(&common.collision_type_3d),
            resistance: resistance(&common.penetration_type),
            // (the record's list of object names after its debris models: the reader calls it `names`)
            attachments: names.iter().filter_map(|a| level.geometries.objects.iter().position(|o| o.name.eq_ignore_ascii_case(a))).collect(),
            start_locked: common.unknown1 & LOCKED_FLAG != 0,
            auto: common.unknown1 & AUTO_FLAG != 0,
            anim,
            // An object's loop sound is its record's fourth name; a door's is not played (the open
            // question in the notes)
            loop_sound: if object && !common.sounds[3].is_empty() && !common.sounds[3].eq_ignore_ascii_case("none") { common.sounds[3].clone() } else { String::new() },
            leaf: Default::default(),
        };
        let mut leaf = read_leaf(&level.geometries.objects[model_index]);

        (door.center_local, door.thin_axis) = leaf_center(leaf.bounds);
        let within = doorway(&level.portals.portals, &mut door);
        leaf.turned_down = matches!(door.motion, Motion::Swing { .. }) && unit[1] < 0.0;
        leaf.breaking = read_breaking(level, &door, leaf.bounds);
        door.leaf = std::sync::Arc::new(leaf);
        out.push(door);
        openings.push(within);
    }
    pair_leaves(&level.portals.portals, &mut out, &openings);
    out
}

/// Which actors trigger a MAP touchplate, chosen from its record name
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchFilter {
    /// Any human actor (operatives, terrorists, hostages)
    All,
    /// Operatives only (record name contains "team")
    Team,
    /// Vehicles only (record name contains "vehicle")
    Vehicle,
}

/// A press-and-release floor trigger from a MAP's object list that toggles attached doors
#[derive(Clone, Debug, PartialEq)]
pub struct Touchplate {
    pub name: String,
    pub origin: V3,
    pub axes: [V3; 3],
    /// Component-wise normalized local-space bounds
    pub min: V3,
    pub max: V3,
    pub filter: TouchFilter,
    /// Indices into `doors(level)` driven by this plate
    pub doors: Vec<usize>,
}

impl Touchplate {
    /// Actor filter chosen from a touchplate's record name
    pub fn filter_for(name: &str) -> TouchFilter {
        if name.contains("team") {
            TouchFilter::Team
        } else if name.contains("vehicle") {
            TouchFilter::Vehicle
        } else {
            TouchFilter::All
        }
    }

    /// World point `p` transformed into the plate's local space
    pub fn to_local(&self, p: V3) -> V3 {
        let d = [p[0] - self.origin[0], p[1] - self.origin[1], p[2] - self.origin[2]];
        std::array::from_fn(|k| {
            let a = self.axes[k];
            d[0] * a[0] + d[1] * a[1] + d[2] * a[2]
        })
    }

    /// Whether an actor with `feet` and `eye` in world space occupies this touchplate:
    /// half-open X/Z containment on feet in local space, and vertical interval overlap on `[feet.y, eye.y]`
    pub fn contains_actor(&self, feet: V3, eye: V3) -> bool {
        let fl = self.to_local(feet);
        if fl[0] < self.min[0] || fl[0] >= self.max[0] || fl[2] < self.min[2] || fl[2] >= self.max[2] {
            return false;
        }
        let el = self.to_local(eye);
        (self.min[1] <= fl[1] || self.min[1] <= el[1]) && (fl[1] <= self.max[1] || el[1] <= self.max[1])
    }
}

/// Every touchplate in the level, with attachment names resolved to indices in `doors`
pub fn touchplates(level: &dyn Level, doors: &[Door]) -> Vec<Touchplate> {
    level.touchplates(doors)
}

/// The touchplates of a `.map`
pub(crate) fn read_touchplates(level: &Map, doors: &[Door]) -> Vec<Touchplate> {
    let mut out = Vec::new();
    for d in &level.dynamic_objects.dynamic_objects {
        let DynamicObjectKind::Touchplate { coordinates: c, attachments, .. } = &d.kind else { continue };
        let tm = &d.tm;
        let axes = [
            [tm.x_axis.x, tm.x_axis.y, tm.x_axis.z],
            [tm.y_axis.x, tm.y_axis.y, tm.y_axis.z],
            [tm.z_axis.x, tm.z_axis.y, tm.z_axis.z],
        ];
        let origin = [tm.position.x, tm.position.y, tm.position.z];
        let min = [c.x1.min(c.x2), c.y1.min(c.y2), c.z1.min(c.z2)];
        let max = [c.x1.max(c.x2), c.y1.max(c.y2), c.z1.max(c.z2)];
        let name = if d.section_name.is_empty() { d.name.clone() } else { d.section_name.clone() };
        let filter = match Touchplate::filter_for(&d.section_name) {
            TouchFilter::All => Touchplate::filter_for(&d.name),
            other => other,
        };
        let mut resolved = Vec::new();
        for att in attachments {
            if let Some(idx) = doors.iter().position(|door| door.name.eq_ignore_ascii_case(att)) {
                if !resolved.contains(&idx) {
                    resolved.push(idx);
                }
            }
        }
        out.push(Touchplate { name, origin, axes, min, max, filter, doors: resolved });
    }
    out
}

/// The latch of a door: the box, in the door's own space, round the small fittings of its model
/// (a knob, a handle), which a shotgun blast breaches the door at. The leaf's big panels are not
/// it. None for a leaf with no such fitting.
pub fn knob(door: &Door) -> Option<(V3, V3)> {
    door.leaf.knob
}

/// `knob` of a leaf's model
fn read_knob(object: &map::Object) -> Option<(V3, V3)> {
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for od in &object.object_datas {
        let (mut glo, mut ghi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for &(a, b, c) in &od.faces.face_indices {
            for i in [a, b, c] {
                let Some(v) = object.vertices.get(i as usize) else { continue };
                for (k, x) in [v.x, v.y, v.z].into_iter().enumerate() {
                    glo[k] = glo[k].min(x);
                    ghi[k] = ghi[k].max(x);
                }
            }
        }
        if glo[0] > ghi[0] || (0..3).any(|k| ghi[k] - glo[k] > KNOB_SIZE) {
            continue;
        }
        for k in 0..3 {
            lo[k] = lo[k].min(glo[k]);
            hi[k] = hi[k].max(ghi[k]);
        }
    }
    (lo[0] <= hi[0]).then_some((lo, hi))
}

/// The biggest a fitting's box is across for it to be a knob and not a panel
const KNOB_SIZE: f32 = 40.0;

/// Where a ray from `from` along `dir` first enters the box `knob` of the door, the door standing
/// shut: the distance along it. `slack` fattens the box.
pub fn through_knob(door: &Door, knob: (V3, V3), from: V3, dir: V3, slack: f32) -> Option<f32> {
    let o = door.unplace(from, 0.0);
    let tip = door.unplace([from[0] + dir[0], from[1] + dir[1], from[2] + dir[2]], 0.0);
    let d: V3 = std::array::from_fn(|k| tip[k] - o[k]);
    let (mut near, mut far) = (0.0f32, f32::INFINITY);
    for k in 0..3 {
        let (lo, hi) = (knob.0[k] - slack, knob.1[k] + slack);
        if d[k].abs() < 1e-6 {
            if o[k] < lo || o[k] > hi {
                return None;
            }
        } else {
            let (a, b) = ((lo - o[k]) / d[k], (hi - o[k]) / d[k]);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
    }
    (near <= far).then_some(near)
}

/// How near a portal's middle must be to the closed leaf's for the door to be in it
const PORTAL_MATCH: f32 = 40.0;

/// Whether `p` lies in a standing opening (a portal's polygon): within `PORTAL_MATCH` of its
/// plane, and inside its outline across the plane
fn in_opening(opening: &[V3], p: V3) -> bool {
    if opening.len() < 3 {
        return false;
    }
    // The plane's normal (Newell's method), which a doorway has level
    let mut n = [0.0f32; 3];
    for (k, a) in opening.iter().enumerate() {
        let b = opening[(k + 1) % opening.len()];
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len < 1e-6 || n[1].abs() / len > 0.3 {
        return false;
    }
    let n = [n[0] / len, n[1] / len, n[2] / len];
    let a = opening[0];
    if ((p[0] - a[0]) * n[0] + (p[1] - a[1]) * n[1] + (p[2] - a[2]) * n[2]).abs() > PORTAL_MATCH {
        return false;
    }
    // Across the plane: along its width (level, in the plane) and up
    let across = [-n[2], 0.0, n[0]];
    let along = |q: V3| q[0] * across[0] + q[2] * across[2];
    let (lo, hi) = opening.iter().fold((f32::MAX, f32::MIN), |(lo, hi), q| (lo.min(along(*q)), hi.max(along(*q))));
    let (bottom, top) = opening.iter().fold((f32::MAX, f32::MIN), |(lo, hi), q| (lo.min(q[1]), hi.max(q[1])));
    (lo..=hi).contains(&along(p)) && (bottom..=top).contains(&p[1])
}

/// The box round the leaf's model in the door's own space (least and greatest corners)
pub fn leaf_box(door: &Door) -> (V3, V3) {
    door.leaf.bounds
}

/// What a leaf's model says of it
fn read_leaf(object: &map::Object) -> Leaf {
    Leaf { triangles: read_triangles(object), bounds: read_bounds(object), knob: read_knob(object), ..Leaf::default() }
}

fn read_bounds(object: &map::Object) -> (V3, V3) {
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for v in &object.vertices {
        for (a, x) in [v.x, v.y, v.z].into_iter().enumerate() {
            lo[a] = lo[a].min(x);
            hi[a] = hi[a].max(x);
        }
    }
    (lo, hi)
}

/// Whether something at `p`, seen from `eye`, stands in front of the leaf of `door` (open `open`
/// of the way, its box `leaf` as `leaf_box` gives it): the line from the eye through `p` goes on
/// to meet the middle of the leaf's thickness, within the leaf. What does, and writes no depth (a
/// puff of dust, a spark, a muzzle flash), is drawn after a leaf seen through, over it; the rest
/// before, under it.
pub fn in_front_of_leaf(door: &Door, open: f32, leaf: (V3, V3), eye: V3, p: V3) -> bool {
    let (lo, hi) = leaf;
    if lo[0] > hi[0] {
        return false;
    }
    let (e, q) = (door.unplace(eye, open), door.unplace(p, open));
    let t = door.thin_axis;
    let d = q[t] - e[t];
    if d.abs() < 1e-6 {
        return false;
    }
    let s = ((lo[t] + hi[t]) / 2.0 - e[t]) / d;
    s > 1.0 && (0..3).filter(|&k| k != t).all(|k| (lo[k]..=hi[k]).contains(&(e[k] + s * (q[k] - e[k]))))
}

/// The middle of the leaf, in the door's own space, and the local axis across its thinnest side
/// (ours: taken as the leaf's thickness, see `Door::thin_axis`)
fn leaf_center((lo, hi): (V3, V3)) -> (V3, usize) {
    let thin = (0..3).min_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b]))).unwrap_or(2);
    ([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0], thin)
}

/// The door leaf as triangles in the door's own space, with the MAP material of each
pub fn leaf_triangles(door: &Door) -> Vec<([V3; 3], usize)> {
    door.leaf.triangles.clone()
}

fn read_triangles(object: &map::Object) -> Vec<([V3; 3], usize)> {
    let mut out = Vec::new();
    for od in &object.object_datas {
        for &(i0, i1, i2) in &od.faces.face_indices {
            let (Some(a), Some(b), Some(c)) = (object.vertices.get(i0 as usize), object.vertices.get(i1 as usize), object.vertices.get(i2 as usize)) else { continue };
            out.push(([[a.x, a.y, a.z], [b.x, b.y, b.z], [c.x, c.y, c.z]], od.material as usize));
        }
    }
    out
}

/// How far short of the opening the leaves' faces may fall on a side and still count as filling it
const COVER_SLACK: f32 = 3.0;

/// How far behind (or in front of) the portal's plane the leaf's face may stand and still count
/// as flush with it
const FLUSH_SLACK: f32 = 2.0;

/// The smallest share of the opening's area that a face must have to be one of the leaf's faces
/// and not a handle or a hinge
const FACE_SHARE: f32 = 0.1;

/// Whether the shut leaves of a doorway cover it for the eye: their big faces, which face along
/// the opening, fill it from side to side and from floor to top (a pair of leaves together), and
/// stand in its plane. A leaf set back from the portal's plane, as Black Ops' are (cl01's door
/// 402 is 9 units behind it, deep in its frame), leaves the doorway's reveals showing on a slant,
/// and the reveals belong to the room beyond: with that room left out, the sky shows there.
///
/// `leaf` is the leaves' triangles and `opening` the corners of the portal. A portal lying flat
/// is left to the old rule, which counts it as covered.
pub fn covers(leaf: &[[V3; 3]], opening: &[V3], slack: f32) -> bool {
    // The opening's normal, by Newell's method
    let mut n = [0.0f32; 3];
    for (i, a) in opening.iter().enumerate() {
        let b = opening[(i + 1) % opening.len()];
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let flat = (n[0] * n[0] + n[2] * n[2]).sqrt();
    if len < 1e-6 || flat < 0.7 * len {
        return true;
    }
    let normal = [n[0] / len, n[1] / len, n[2] / len];
    // Along the opening on the horizontal, up, and how far from its plane
    let along = [n[2] / flat, 0.0, -n[0] / flat];
    let sideways = |p: &V3| p[0] * along[0] + p[2] * along[2];
    let up = |p: &V3| p[1];
    let depth = |p: &V3| (p[0] - opening[0][0]) * normal[0] + (p[1] - opening[0][1]) * normal[1] + (p[2] - opening[0][2]) * normal[2];
    let extent = |points: &[V3], axis: &dyn Fn(&V3) -> f32| points.iter().map(axis).fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
    let (opening_across, opening_up) = (extent(opening, &sideways), extent(opening, &up));
    let opening_area = (opening_across.1 - opening_across.0) * (opening_up.1 - opening_up.0);

    // The leaf's faces that face along the opening and are a good share of it
    let mut face_points: Vec<V3> = Vec::new();
    let mut nearest = f32::MAX;
    for t in leaf {
        let (u, v) = ([t[1][0] - t[0][0], t[1][1] - t[0][1], t[1][2] - t[0][2]], [t[2][0] - t[0][0], t[2][1] - t[0][1], t[2][2] - t[0][2]]);
        let c = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let area2 = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
        let facing = (c[0] * normal[0] + c[1] * normal[1] + c[2] * normal[2]).abs();
        if area2 / 2.0 < FACE_SHARE * opening_area || facing < 0.99 * area2 {
            continue;
        }
        nearest = nearest.min(t.iter().map(|p| depth(p).abs()).sum::<f32>() / 3.0);
        face_points.extend(t);
    }
    if face_points.is_empty() {
        return false;
    }
    let fills = [(&sideways as &dyn Fn(&V3) -> f32, opening_across), (&up, opening_up)].iter().all(|(axis, (lo, hi))| {
        let (leaf_lo, leaf_hi) = extent(&face_points, axis);
        leaf_lo <= lo + slack && leaf_hi >= hi - slack
    });
    fills && nearest <= FLUSH_SLACK
}

/// For each portal, whether the doors in it, shut, cover its opening. A portal with no door in
/// it counts as covered.
pub fn covered_portals(level: &dyn Level, doors: &[Door]) -> Vec<bool> {
    let mut leaves: Vec<Vec<[V3; 3]>> = vec![Vec::new(); level.portals().len()];
    for d in doors {
        if let Some(p) = d.portal {
            leaves[p].extend(leaf_triangles(d).into_iter().map(|(t, _)| t.map(|v| d.place(v, 0.0))));
        }
    }
    level.portals().iter().zip(leaves).map(|(portal, leaf)| {
        let opening: Vec<V3> = portal.coordinates.iter().map(|v| [v.x, v.y, v.z]).collect();
        leaf.is_empty() || covers(&leaf, &opening, COVER_SLACK)
    }).collect()
}

/// The portals that shut doors block for drawing: where they cover the opening (see `covers`),
/// and none of their doors is seen through (`see_through`, by portal). Where a door does not
/// cover it, or is seen through (BT02's paper doors, whose texture is blended by its alpha), the
/// room beyond is drawn through it, and the door in front of that.
pub fn blocked_for_drawing(blocked: &[bool], covered: &[bool], see_through: &[bool]) -> Vec<bool> {
    blocked.iter().zip(covered).enumerate().map(|(p, (&b, &c))| b && c && !see_through.get(p).copied().unwrap_or(false)).collect()
}

/// For each of `portals` portals, whether a door in it is seen through: one of `doors` whose
/// `see_through` is set (its leaf's texture is blended by its alpha)
pub fn see_through_portals(portals: usize, doors: &[Door], see_through: &[bool]) -> Vec<bool> {
    let mut out = vec![false; portals];
    for (d, &through) in doors.iter().zip(see_through) {
        if let Some(p) = d.portal.filter(|&p| through && p < portals) {
            out[p] = true;
        }
    }
    out
}

/// Whether the doorway `portal` is shut: every door in it shut (a pair of leaves shares one)
pub fn portal_shut(doors: &[Door], states: &[DoorState], portal: usize) -> bool {
    doors.iter().zip(states).filter(|(d, _)| d.portal == Some(portal)).all(|(_, s)| s.closed())
}

/// Ours: a door less than half open costs a path as shut. The planner and the tactical view
/// take a door this far open or more as a way through; below it, a leaf left ajar is still in
/// the way.
pub const SHUT_BELOW: f32 = 0.5;

/// Whether a path counts the door as shut (see `SHUT_BELOW`)
pub fn counts_shut(s: &DoorState) -> bool {
    s.open < SHUT_BELOW
}

/// Ours: how far a cracked door's leaf turns, in degrees: enough for an eye or a muzzle at the
/// gap, little enough that the leaf still covers the one at it
pub const CRACK_DEGREES: f32 = 25.0;
/// Ours: how much of its way a cracked sliding door moves
pub const CRACK_SLIDE: f32 = 0.15;

/// The opening (0..1) that cracks `door`: the share of its swing that turns the leaf
/// `CRACK_DEGREES`, or `CRACK_SLIDE` of a slide. A leaf that turns less than that opens fully.
pub fn crack_amount(door: &Door) -> f32 {
    match door.motion {
        Motion::Swing { angle } => (CRACK_DEGREES.to_radians() / angle.abs().max(1e-6)).min(1.0),
        Motion::Spin { amount, .. } => (CRACK_DEGREES.to_radians() / amount.abs().max(f32::EPSILON)).min(1.0),
        Motion::Slide { .. } | Motion::Loop { .. } => CRACK_SLIDE,
    }
}

/// What a door takes before it gives, by its record's toughness word. A door is never weaker than
/// heavy, so light and medium ones count as heavy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Toughness {
    #[default]
    Heavy,
    ExtraHeavy,
    /// Any other word: kicked open, never destroyed
    Indestructible,
}

impl Toughness {
    pub fn of(word: &str) -> Toughness {
        match word {
            "light" | "medium" | "heavy" => Toughness::Heavy,
            "extraheavy" => Toughness::ExtraHeavy,
            _ => Toughness::Indestructible,
        }
    }

    /// The door's own points, which only blasts take, and its lock's, which bullets take too
    pub fn points(self) -> (i32, i32) {
        match self {
            Toughness::Heavy => (70, 60),
            Toughness::ExtraHeavy | Toughness::Indestructible => (150, 100),
        }
    }
}

/// What a door's record says of it being broken
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Breaking {
    pub toughness: Toughness,
    /// The models of the pieces it throws, in the record's order; none for a door that only vanishes
    pub debris: Vec<String>,
    /// The least and most a piece's model is scaled
    pub scale: (f32, f32),
    /// The sound a bullet striking the leaf makes; empty for none
    pub hit_sound: String,
    /// Half the leaf's thinnest side
    pub half_thin: f32,
}

/// `door`'s breaking, from its record; the default (a heavy door with no pieces) for a door with none
pub fn breaking(door: &Door) -> Breaking {
    door.leaf.breaking.clone()
}

fn read_breaking(level: &Map, door: &Door, (lo, hi): (V3, V3)) -> Breaking {
    let found = level.dynamic_objects.dynamic_objects.iter().find_map(|d| match &d.kind {
        DynamicObjectKind::RepeatableTouchplate { common, attachments, unknown2, .. } if d.section_name == door.name => Some((common, attachments, unknown2)),
        _ => None,
    });
    let Some((common, attachments, unknown2)) = found else { return Breaking::default() };
    Breaking {
        toughness: Toughness::of(&common.destruction_category),
        debris: attachments.clone(),
        scale: (unknown2[0], unknown2[1]),
        hit_sound: Some(common.sounds[0].clone()).filter(|s| !s.eq_ignore_ascii_case("none")).unwrap_or_default(),
        half_thin: (hi[door.thin_axis] - lo[door.thin_axis]) / 2.0,
    }
}

/// How open a door is, and which way it is going
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DoorState {
    /// 0 closed to 1 open
    pub open: f32,
    /// Where it is heading: true to open, false to close
    pub opening: bool,
    /// A free target in 0..1 that the door moves to, up or down, and stops at. None goes all
    /// the way, open or shut as `opening` says. Only a sim with `free_doors` keeps one.
    pub aim: Option<f32>,
    /// A repeating animation (`Door::anim`) is standing still: not yet started, or stopped. Once
    /// started it turns round at its ends and never stops by itself. A one-time door has none (it
    /// is moving while it is short of its target).
    pub still: bool,
    /// An animated object's loop sound is playing: from the start of the mission, until a toggle
    /// stops it (see `press`)
    pub loop_on: bool,
    /// A leaf held where it stands by a man in its way, and the seconds it still waits after he is
    /// gone (none: not yet counting)
    pub blocked: bool,
    pub wait: Option<f32>,
    /// The seconds a leaf that was just pressed still takes no other press (`Sim::double_doors`)
    pub busy: f32,
    /// The leaf is destroyed: there is no leaf any more, and its doorway stays open
    pub gone: bool,
    /// Opening or closing at twice its speed, until it gets there
    pub fast: bool,
    /// The door's points and its lock's, once a hit has taken from them
    pub points: Option<(i32, i32)>,
}

/// A man's body to a door's leaf: a vertical cylinder of this radius and this height above his
/// feet, in map units, whatever his posture
pub const ACTOR_RADIUS: f32 = 36.25;
pub const ACTOR_HEIGHT: f32 = 158.0;
/// How far either side of the way a leaf moves a man in its way is held by it, as an angle
pub const BLOCK_ARC: f32 = 1.570796;
/// How long a leaf waits, after the man who held it is gone, before it moves on
pub const BLOCK_WAIT: f32 = 0.4;
/// How long a leaf that was pressed takes no other press
pub const BUSY_SECONDS: f32 = 1.0;
/// A turning leaf turned this far or farther, in radians, is held by no one
pub const HELD_UNDER: f32 = 0.523333;
/// The way a turning leaf's middle moves is taken over this share of a second of its turning
pub const WAY_SECONDS: f32 = 0.025;
/// How far a leaf's model box is grown on every side when leaves are linked
pub const LINK_MARGIN: f32 = 5.0;
/// How long a later game's moving leaf waits on a man it would touch before it turns round (its own rule)
pub const LATER_BLOCK_SECONDS: f32 = 5.0;

/// Whether the model boxes of two leaves, as they stand shut and grown by `LINK_MARGIN`, overlap as turned boxes
/// (touching counts)
pub fn leaves_overlap(a: &Door, b: &Door) -> bool {
    let sub = |p: V3, q: V3| [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    let dot = |p: V3, q: V3| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
    let cross = |p: V3, q: V3| [p[1] * q[2] - p[2] * q[1], p[2] * q[0] - p[0] * q[2], p[0] * q[1] - p[1] * q[0]];
    // A box as its middle and its three half sides in the world
    let turned_box = |d: &Door| {
        let (lo, hi) = d.leaf.bounds;
        let mid: V3 = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
        let middle = d.place(mid, 0.0);
        let half: [V3; 3] = std::array::from_fn(|k| {
            let mut p = mid;
            p[k] = hi[k] + LINK_MARGIN;
            sub(d.place(p, 0.0), middle)
        });
        (middle, half)
    };
    let ((ca, ha), (cb, hb)) = (turned_box(a), turned_box(b));
    let across = ha.iter().flat_map(|&p| hb.iter().map(move |&q| cross(p, q)));
    ha.iter().chain(&hb).copied().chain(across).all(|n| {
        let reach: f32 = ha.iter().chain(&hb).map(|&h| dot(h, n).abs()).sum();
        dot(sub(ca, cb), n).abs() <= reach
    })
}

impl DoorState {
    /// Where the door is moving to: its aim, else all the way open or shut
    pub fn target(&self) -> f32 {
        self.aim.unwrap_or(if self.opening { 1.0 } else { 0.0 })
    }

    /// The state of a door at the start of the mission: still, but for a repeating animation whose
    /// record has the moving flag. An animated object starts at 0 going forward whatever its flag;
    /// a door starts at 0 going back, and is turned forward by its first press or by its own
    /// turning round at 0.
    pub fn at_start(door: &Door) -> DoorState {
        let Some(a) = door.anim else { return DoorState::default() };
        DoorState { opening: a.object, still: !a.at_start, loop_on: !door.loop_sound.is_empty(), ..DoorState::default() }
    }

    /// Move `dt` seconds toward the target; true if it moved
    pub fn advance(&mut self, door: &Door, dt: f32) -> bool {
        match door.anim {
            Some(Anim { repeat: Repeat::Once, speed, amount, .. }) => return self.go_once(speed, amount, dt),
            Some(Anim { repeat: Repeat::Oscillate, speed, amount, .. }) => return self.oscillate(speed, amount, dt),
            Some(Anim { repeat: Repeat::Loop, speed, amount, .. }) => return self.turn(speed, amount, dt),
            None => {}
        }
        let target = self.target();
        if self.open == target {
            return false;
        }
        // A later game's clip is played in its own time, however short
        let seconds = if door.leaf.track.is_some() { door.seconds.max(f32::MIN_POSITIVE) } else { door.seconds.max(0.05) };
        let step = dt / seconds * if self.fast { 2.0 } else { 1.0 };
        self.open = if target > self.open { (self.open + step).min(target) } else { (self.open - step).max(target) };
        if self.open == target {
            self.fast = false;
        }
        true
    }

    /// One step of a one-time object, `open` being the share of `amount` gone: on by `speed` a
    /// second, and stopped (not moving) on reaching the whole amount. True if it moved.
    fn go_once(&mut self, speed: f32, amount: f32, dt: f32) -> bool {
        if self.still {
            return false;
        }
        let before = self.open;
        if amount != 0.0 {
            self.open = (self.open + speed * dt / amount.abs()).min(1.0);
        } else {
            self.open = 1.0;
        }
        if self.open >= 1.0 {
            self.still = true;
        }
        self.open != before
    }

    /// One step of an oscillation, `open` being the share of `amount` gone: forward goes on by
    /// `speed` a second and back comes toward 0 the same, each held at its end; at 0 or at the
    /// whole amount the direction turns round and the motion goes on. True if it moved.
    fn oscillate(&mut self, speed: f32, amount: f32, dt: f32) -> bool {
        if self.still {
            return false;
        }
        let before = self.open;
        if amount != 0.0 {
            let step = speed * dt / amount.abs();
            self.open = if self.opening { (self.open + step).min(1.0) } else { (self.open - step).max(0.0) };
        } else {
            self.open = 0.0;
        }
        if self.open == 1.0 || self.open == 0.0 {
            self.opening = !self.opening;
        }
        self.open != before
    }

    /// One step of a looping rotation, `open` being the angle in radians: forward goes on by `speed`
    /// a second and starts over from 0 at a whole turn, with what went over dropped; back goes
    /// down by the same, wrapping to 0 only when the record's `amount` is not above minus a whole
    /// turn. True if it moved.
    fn turn(&mut self, speed: f32, amount: f32, dt: f32) -> bool {
        if self.still {
            return false;
        }
        let before = self.open;
        if self.opening {
            self.open += speed * dt;
            if self.open >= TURN {
                self.open = 0.0;
            }
        } else {
            self.open -= speed * dt;
            if !(amount > -TURN) {
                self.open = 0.0;
            }
        }
        self.open != before
    }

    /// What a plate edge or a use does to the door or object, as the sim presses it; the way it
    /// now heads (opening, or for an object whether it is moving). An animated object (section 15)
    /// starts or stops, keeping its direction: stopping stops its loop sound too, starting starts
    /// it (one that is playing goes on). Any other door reverses and goes all the way: a press
    /// never stops a door, and a repeating one goes on turning round.
    pub fn press(&mut self, door: &Door) -> bool {
        if door.anim.is_some_and(|a| a.object) {
            if self.still {
                self.still = false;
                self.loop_on = !door.loop_sound.is_empty();
            } else {
                self.still = true;
                self.loop_on = false;
            }
            !self.still
        } else {
            let opening = !self.opening;
            self.head(opening);
            opening
        }
    }

    /// Aim the door at `a` (held to 0..1): it moves there and stops. Any opening counts as
    /// opening, so a use then closes it.
    pub fn set_aim(&mut self, a: f32) {
        let a = a.clamp(0.0, 1.0);
        self.aim = Some(a);
        self.opening = a > 0.0;
    }

    /// Go all the way open, or shut, dropping any aim: what a use, an opener or a blast does
    pub fn head(&mut self, opening: bool) {
        self.aim = None;
        self.opening = opening;
        self.still = false;
    }

    /// Whether something that wants the door fully open has to start it: it is not open and
    /// not already going all the way (opening with no aim, or aimed all the way open)
    pub fn wants_opening(&self) -> bool {
        self.open < 1.0 && self.target() < 1.0
    }

    /// Whether it has come to rest where it was aimed, part open: it counts as opening and moves no further
    pub fn resting_ajar(&self) -> bool {
        self.aim.is_some_and(|a| self.open == a && a > 0.0 && a < 1.0)
    }

    /// Whether it is on its way open, or open: not one that rests part open
    pub fn heading_open(&self) -> bool {
        self.opening && !self.resting_ajar()
    }

    /// Fully closed: nothing can pass or be seen through
    pub fn closed(&self) -> bool {
        self.open <= 0.0 && !self.opening
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // k02's double door between rooms 114 and 117: with its records' axes kept both leaves open to the same side of the
    // doorway, as a pair does; taken as if both pointed up, one of them opens to the other side
    #[test]
    fn on_k02_both_leaves_of_a_double_door_open_to_the_same_side() {
        let path = std::path::Path::new("data/map/k02/k02.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let level = map::read(path).expect("k02 loads");
        let (mut all, down) = (doors(&level), turned_down(&level));
        let at = |all: &[Door], name: &str| all.iter().position(|d| d.name.eq_ignore_ascii_case(name)).expect("the leaf is there");
        let (a, b) = (at(&all, "114_doorknob"), at(&all, "114_doorknob01"));
        // How far the open leaf's middle is from the doorway, along its normal, by the shut leaf's face
        let n = all[a].normal();
        let side = |d: &Door| { let (o, c) = (d.center(1.0), d.center(0.0)); (o[0] - c[0]) * n[0] + (o[2] - c[2]) * n[2] };
        assert!(side(&all[a]) * side(&all[b]) < 0.0, "{} {}", side(&all[a]), side(&all[b]));
        assert!(down.contains(&a) != down.contains(&b), "one of the two axes points down");
        for i in &down {
            all[*i].turn_back();
        }
        assert!(side(&all[a]) * side(&all[b]) > 0.0, "{} {}", side(&all[a]), side(&all[b]));
        assert_eq!(down.len(), 59, "k02's doors with their axis down");
    }
    use std::path::Path;

    fn load(path: &str) -> Option<Map> {
        let path = Path::new(path);
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return None;
        }
        Some(map::read(path).expect("map loads"))
    }

    /// A door of `motion` with a repeating animation of `speed` and `amount`
    fn animated(motion: Motion, repeat: Repeat, speed: f32, amount: f32, object: bool, at_start: bool) -> Door {
        Door {
            name: "a".into(), model: "a".into(), model_index: 0, origin: [10.0, 20.0, 30.0],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], motion, seconds: 0.0,
            open_sound: String::new(), close_sound: String::new(), portal: None, rooms: vec![], center_local: [0.0; 3], thin_axis: 2,
            ray_body: RayBody::None, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false,
            anim: Some(Anim { repeat, speed, amount, object, at_start }), loop_sound: String::new(),
            leaf: Default::default(),
        }
    }

    /// Steps `s` for `ticks` ticks of `dt`
    fn steps(s: &mut DoorState, d: &Door, ticks: usize, dt: f32) {
        for _ in 0..ticks {
            s.advance(d, dt);
        }
    }

    #[test]
    fn the_type_words_are_exact_and_any_other_is_no_type() {
        assert_eq!(AnimType::of("oneTimeRotation"), AnimType::OneTimeRotation);
        assert_eq!(AnimType::of("oneTimeTranslation"), AnimType::OneTimeTranslation);
        assert_eq!(AnimType::of("oscilateRotation"), AnimType::OscilateRotation);
        assert_eq!(AnimType::of("oscilateTranslation"), AnimType::OscilateTranslation);
        assert_eq!(AnimType::of("loopRotation"), AnimType::LoopRotation);
        for word in ["none", "NONE", "", "OscilateRotation", "oscillateRotation", "looprotation", "loopRotation "] {
            assert_eq!(AnimType::of(word), AnimType::None, "{word:?}");
            assert!(!moves_by(word), "{word:?}");
        }
    }

    #[test]
    fn an_oscillation_swings_between_0_and_its_amount_for_ever_and_the_overshoot_is_dropped() {
        // 2 a second over an amount of 1: half a period of 0.5 s, a full swing of 1 s
        let door = animated(Motion::Slide { dir: [0.0, 0.0, 1.0], distance: 1.0 }, Repeat::Oscillate, 2.0, 1.0, false, false);
        let mut s = DoorState { still: false, ..DoorState::default() };
        // Going back at 0 it turns round, and moves nothing that tick
        assert!(!s.advance(&door, 0.1));
        assert!(s.opening);
        steps(&mut s, &door, 2, 0.1);
        assert!((s.open - 0.4).abs() < 1e-5, "{}", s.open);
        // A step of 0.4 s would go to 1.2: held at the end, and the direction turns
        s.advance(&door, 0.4);
        assert_eq!((s.open, s.opening), (1.0, false));
        // Back from the end, with nothing carried over
        s.advance(&door, 0.1);
        assert!((s.open - 0.8).abs() < 1e-5, "{}", s.open);
        s.advance(&door, 1.0);
        assert_eq!((s.open, s.opening), (0.0, true));
        // And on for ever
        for _ in 0..4 {
            s.advance(&door, 0.5);
            s.advance(&door, 0.5);
        }
        assert!(s.open == 0.0 || s.open == 1.0);
        assert!(!s.still);
    }

    #[test]
    fn an_oscillation_with_a_negative_amount_swings_to_its_side_and_still_comes_back() {
        let door = animated(Motion::Spin { axis: [0.0, 1.0, 0.0], amount: -2.0 }, Repeat::Oscillate, 1.0, -2.0, false, false);
        let mut s = DoorState { opening: true, still: false, ..DoorState::default() };
        steps(&mut s, &door, 10, 0.1);
        assert!((s.open - 0.5).abs() < 1e-5, "{}", s.open);
        // Half the way to -2 radians: local +z turns to -sin(1) along x
        let turned = door.place([0.0, 0.0, 100.0], s.open);
        assert!((turned[0] - 10.0 + 100.0 * 1.0f32.sin()).abs() < 1e-3, "{turned:?}");
        steps(&mut s, &door, 12, 0.1);
        assert!(!s.opening && s.open > 0.85, "turned round at the end: {} {}", s.open, s.opening);
        steps(&mut s, &door, 25, 0.1);
        assert!(s.opening && s.open < 0.5, "and again at 0: {} {}", s.open, s.opening);
    }

    #[test]
    fn a_still_oscillation_does_not_move_until_a_press_and_a_press_only_reverses_it() {
        let door = animated(Motion::Slide { dir: [1.0, 0.0, 0.0], distance: 10.0 }, Repeat::Oscillate, 10.0, 10.0, false, false);
        let mut s = DoorState::at_start(&door);
        assert!(s.still);
        assert!(!s.advance(&door, 1.0) && s.open == 0.0);
        // A press on a door reverses it (closing, so opening now) and starts it
        assert!(s.press(&door));
        assert!(!s.still && s.opening);
        s.advance(&door, 0.5);
        assert!((s.open - 0.5).abs() < 1e-5);
        // A press while going reverses it and never stops it
        assert!(!s.press(&door));
        assert!(!s.still && !s.opening);
        s.advance(&door, 0.25);
        assert!((s.open - 0.25).abs() < 1e-5);
    }

    #[test]
    fn a_record_with_the_moving_flag_runs_from_the_start() {
        let door = animated(Motion::Loop { axis: [0.0, 1.0, 0.0] }, Repeat::Loop, 2.0, TURN, true, true);
        let mut s = DoorState::at_start(&door);
        assert!(!s.still);
        s.advance(&door, 0.5);
        assert!((s.open - 1.0).abs() < 1e-5, "an object starts going forward: {}", s.open);
        let held = animated(Motion::Loop { axis: [0.0, 1.0, 0.0] }, Repeat::Loop, 2.0, TURN, true, false);
        assert!(DoorState::at_start(&held).still);
        // A one-time door has no such state
        let mut once = animated(Motion::Slide { dir: [1.0, 0.0, 0.0], distance: 10.0 }, Repeat::Loop, 2.0, 10.0, false, false);
        once.anim = None;
        assert!(!DoorState::at_start(&once).still);
    }

    #[test]
    fn an_object_starts_at_0_going_forward_moving_or_not_and_a_door_starts_going_back() {
        for at_start in [false, true] {
            let object = animated(Motion::Slide { dir: [1.0, 0.0, 0.0], distance: 10.0 }, Repeat::Oscillate, 10.0, 10.0, true, at_start);
            let s = DoorState::at_start(&object);
            assert!(s.opening && s.open == 0.0 && s.still == !at_start, "object, flag {at_start}: {s:?}");
            let door = animated(Motion::Slide { dir: [1.0, 0.0, 0.0], distance: 10.0 }, Repeat::Oscillate, 10.0, 10.0, false, at_start);
            let s = DoorState::at_start(&door);
            assert!(!s.opening && s.open == 0.0 && s.still == !at_start, "door, flag {at_start}: {s:?}");
        }
        // A toggle keeps the direction: an object that was still goes forward when started
        let object = animated(Motion::Slide { dir: [1.0, 0.0, 0.0], distance: 10.0 }, Repeat::Oscillate, 10.0, 10.0, true, false);
        let mut s = DoorState::at_start(&object);
        assert!(s.press(&object) && s.opening);
        s.advance(&object, 0.5);
        assert!((s.open - 0.5).abs() < 1e-5);
    }

    #[test]
    fn a_door_with_the_moving_flag_goes_by_its_type_from_its_start_going_back() {
        // Types 1 and 2 (no `Anim`): going back from 0 they do not move
        let mut one_time = animated(Motion::Slide { dir: [1.0, 0.0, 0.0], distance: 10.0 }, Repeat::Oscillate, 10.0, 10.0, false, true);
        one_time.anim = None;
        let mut s = DoorState::at_start(&one_time);
        assert!(!s.advance(&one_time, 1.0) && s.open == 0.0);
        // Types 3 and 4: held for a tick at 0, then forward
        let osc = animated(Motion::Slide { dir: [1.0, 0.0, 0.0], distance: 10.0 }, Repeat::Oscillate, 10.0, 10.0, false, true);
        let mut s = DoorState::at_start(&osc);
        assert!(!s.advance(&osc, 0.1) && s.open == 0.0 && s.opening, "the first tick turns it round at 0");
        assert!(s.advance(&osc, 0.1) && s.open > 0.0, "and the second goes forward");
        // Type 5: the negative way for ever, no wrap
        let spin = animated(Motion::Loop { axis: [0.0, 1.0, 0.0] }, Repeat::Loop, 2.0, TURN, false, true);
        let mut s = DoorState::at_start(&spin);
        steps(&mut s, &spin, 100, 0.1);
        assert!((s.open + 20.0).abs() < 1e-3 && !s.still, "{}", s.open);
    }

    #[test]
    fn a_one_time_object_goes_forward_once_stops_at_its_amount_and_a_toggle_carries_it_on_never_back() {
        let object = animated(Motion::Slide { dir: [1.0, 0.0, 0.0], distance: 10.0 }, Repeat::Once, 10.0, 10.0, true, false);
        let mut s = DoorState::at_start(&object);
        assert!(s.still && s.opening);
        assert!(!s.advance(&object, 1.0) && s.open == 0.0, "stands until a toggle");
        // Started, it goes a quarter of the way, and a toggle while moving pauses it where it is
        assert!(s.press(&object));
        s.advance(&object, 0.25);
        assert!((s.open - 0.25).abs() < 1e-5 && !s.still);
        assert!(!s.press(&object));
        assert!(!s.advance(&object, 1.0) && (s.open - 0.25).abs() < 1e-5);
        // The next carries on forward, to the amount, and stops there on its own
        assert!(s.press(&object));
        s.advance(&object, 0.5);
        assert!((s.open - 0.75).abs() < 1e-5);
        s.advance(&object, 5.0);
        assert!(s.open == 1.0 && s.still && s.opening, "{s:?}");
        // At the end a toggle starts it and it stops at once, with no motion; it never comes back
        assert!(s.press(&object));
        assert!(!s.advance(&object, 1.0) && s.open == 1.0 && s.still && s.opening);
        // A negative amount goes the other way along its run: the share still runs 0 to 1
        let back = animated(Motion::Slide { dir: [1.0, 0.0, 0.0], distance: -10.0 }, Repeat::Once, 10.0, -10.0, true, true);
        let mut s = DoorState::at_start(&back);
        s.advance(&back, 0.5);
        assert!((s.open - 0.5).abs() < 1e-5);
    }

    #[test]
    fn an_objects_toggle_starts_and_stops_its_loop_sound_and_a_door_has_none() {
        let mut object = animated(Motion::Loop { axis: [0.0, 1.0, 0.0] }, Repeat::Loop, 1.0, TURN, true, false);
        object.loop_sound = "hum.wav".into();
        let mut s = DoorState::at_start(&object);
        assert!(s.loop_on && s.still, "sounding from the start, standing");
        assert!(s.press(&object) && s.loop_on, "started: the sound goes on");
        assert!(!s.press(&object) && !s.loop_on && s.still, "stopped, and the sound with it");
        assert!(s.press(&object) && s.loop_on);
        let mut door = animated(Motion::Slide { dir: [1.0, 0.0, 0.0], distance: 10.0 }, Repeat::Oscillate, 10.0, 10.0, false, false);
        door.loop_sound = String::new();
        assert!(!DoorState::at_start(&door).loop_on);
    }

    #[test]
    fn a_looping_rotation_wraps_forward_at_a_whole_turn_with_the_overshoot_dropped() {
        let door = animated(Motion::Loop { axis: [0.0, 1.0, 0.0] }, Repeat::Loop, 10.471975, TURN, true, true);
        let mut s = DoorState::at_start(&door);
        // 0.733 radians a tick: 8 ticks make 5.864, the 9th passes a whole turn and starts over from 0
        steps(&mut s, &door, 8, 0.07);
        assert!((s.open - 8.0 * 0.733_038).abs() < 1e-3 && s.open < TURN, "{}", s.open);
        s.advance(&door, 0.07);
        assert_eq!(s.open, 0.0);
        s.advance(&door, 0.07);
        assert!((s.open - 0.733_038).abs() < 1e-4, "{}", s.open);
        // It never stops by itself
        steps(&mut s, &door, 200, 0.07);
        assert!(!s.still);
    }

    #[test]
    fn a_looping_rotation_going_back_keeps_going_down_unless_its_amount_is_a_turn_back() {
        let ordinary = animated(Motion::Loop { axis: [0.0, 1.0, 0.0] }, Repeat::Loop, 3.0, TURN, true, true);
        let mut s = DoorState { open: 1.0, opening: false, still: false, ..DoorState::default() };
        steps(&mut s, &ordinary, 4, 1.0);
        assert!((s.open - (1.0 - 12.0)).abs() < 1e-4, "no wrap with an ordinary amount: {}", s.open);
        // An amount of no more than minus a whole turn takes the angle to 0 at each step
        let odd = animated(Motion::Loop { axis: [0.0, 1.0, 0.0] }, Repeat::Loop, 3.0, -TURN, true, true);
        let mut s = DoorState { open: 1.0, opening: false, still: false, ..DoorState::default() };
        s.advance(&odd, 1.0);
        assert_eq!(s.open, 0.0);
    }

    #[test]
    fn using_an_object_starts_and_stops_it_and_keeps_its_direction() {
        let object = animated(Motion::Loop { axis: [0.0, 1.0, 0.0] }, Repeat::Loop, 1.0, TURN, true, false);
        let mut s = DoorState { opening: false, ..DoorState::at_start(&object) };
        assert!(s.still);
        assert!(s.press(&object), "started");
        assert!(!s.opening, "direction kept");
        s.advance(&object, 1.0);
        assert!(s.open < 0.0);
        assert!(!s.press(&object), "stopped");
        let at = s.open;
        s.advance(&object, 1.0);
        assert_eq!(s.open, at);
        s.press(&object);
        s.advance(&object, 1.0);
        assert!(s.open < at, "went on the same way");
    }

    #[test]
    fn a_spin_and_a_loop_turn_about_their_world_axis_through_the_origin() {
        let spin = animated(Motion::Spin { axis: [0.0, 1.0, 0.0], amount: std::f32::consts::PI }, Repeat::Oscillate, 1.0, std::f32::consts::PI, false, false);
        // Half open is a quarter turn about up: local +z goes to +x
        let p = spin.place([0.0, 5.0, 100.0], 0.5);
        assert!((p[0] - 110.0).abs() < 1e-3 && (p[1] - 25.0).abs() < 1e-4 && (p[2] - 30.0).abs() < 1e-3, "{p:?}");
        let lp = animated(Motion::Loop { axis: [0.0, 1.0, 0.0] }, Repeat::Loop, 1.0, TURN, true, true);
        let q = lp.place([0.0, 5.0, 100.0], std::f32::consts::FRAC_PI_2);
        assert!((q[0] - 110.0).abs() < 1e-3 && (q[2] - 30.0).abs() < 1e-3, "{q:?}");
        for (door, open) in [(&spin, 0.3), (&spin, 1.0), (&lp, 2.5), (&lp, -1.0)] {
            let at = [12.0, 34.0, -56.0];
            let back = door.unplace(door.place(at, open), open);
            assert!((0..3).all(|k| (back[k] - at[k]).abs() < 1e-3), "{:?} at {open}: {back:?}", door.motion);
        }
        // A record with no axis turns nothing
        let none = animated(Motion::Loop { axis: [0.0; 3] }, Repeat::Loop, 1.0, TURN, true, true);
        assert_eq!(none.place([1.0, 2.0, 3.0], 1.0), [11.0, 22.0, 33.0]);
    }

    // Training's t01 is the main user of the repeating types: its targets swing, slide and spin
    // as the records say
    #[test]
    fn t01s_targets_move_as_their_records_say() {
        let Some(map) = load("data/map/t01/t01.map") else { return };
        let all = doors(&map);
        let find = |name: &str| all.iter().find(|d| d.name == name).unwrap_or_else(|| panic!("no {name}"));
        // Type 3: half a turn about up in 0.9 s, started by its plate (a press), then on for ever
        let turner = find("105_adoor_11");
        assert_eq!(turner.motion, Motion::Spin { axis: [0.0, 1.0, 0.0], amount: std::f32::consts::PI });
        let mut s = DoorState::at_start(turner);
        assert!(s.still, "flag 0x4 only: it waits for its plate");
        s.press(turner);
        steps(&mut s, turner, 45, 0.01);
        assert!((s.open - 0.5).abs() < 0.01, "{}", s.open);
        steps(&mut s, turner, 50, 0.01);
        assert!(!s.opening, "turned round at the end: {} {}", s.open, s.opening);
        steps(&mut s, turner, 100, 0.01);
        assert!(!s.still && s.open < 1.0, "it swings back");
        // Type 4: slides 480 along z at 210 a second, and back
        let slider = find("105_adoor_04");
        let Motion::Slide { dir, distance } = slider.motion else { panic!("{:?}", slider.motion) };
        assert_eq!((dir, distance), ([0.0, 0.0, 1.0], 480.0));
        let mut s = DoorState::at_start(slider);
        s.press(slider);
        steps(&mut s, slider, 100, 0.01);
        assert!((s.open * 480.0 - 210.0).abs() < 0.5, "{}", s.open * 480.0);
        let (a, b) = (slider.place([0.0; 3], 0.0), slider.place([0.0; 3], s.open));
        assert!((b[2] - a[2] - 210.0).abs() < 0.5 && (b[0] - a[0]).abs() < 1e-3, "{a:?} {b:?}");
        steps(&mut s, slider, 160, 0.01);
        assert!(!s.opening && s.open < 1.0, "turned round at the far end: {} {}", s.open, s.opening);
        // Type 5: the fan of section 15 spins from the start, an object
        let fan = find("105_anim01");
        assert!(fan.anim.is_some_and(|a| a.object && a.repeat == Repeat::Loop && a.at_start));
        assert!(matches!(fan.motion, Motion::Loop { axis } if axis == [0.0, 1.0, 0.0]));
        let mut s = DoorState::at_start(fan);
        assert!(!s.still);
        steps(&mut s, fan, 8, 0.07);
        assert!(s.open > 5.0 && s.open < TURN, "{}", s.open);
        steps(&mut s, fan, 1, 0.07);
        assert_eq!(s.open, 0.0);
        // None of them fills a doorway
        assert!(all.iter().filter(|d| d.anim.is_some()).all(|d| d.portal.is_none()));
    }

    // A doorway 100 wide and 200 high in the plane z = 50, as a leaf pair covers or misses it
    fn doorway() -> Vec<V3> {
        vec![[0.0, 0.0, 50.0], [100.0, 0.0, 50.0], [100.0, 200.0, 50.0], [0.0, 200.0, 50.0]]
    }

    // A leaf's big face, as two triangles, in the plane z
    fn leaf(x: (f32, f32), y: (f32, f32), z: f32) -> Vec<[V3; 3]> {
        let (a, b, c, d) = ([x.0, y.0, z], [x.1, y.0, z], [x.1, y.1, z], [x.0, y.1, z]);
        vec![[a, b, c], [a, c, d]]
    }

    #[test]
    fn a_leafs_face_is_across_its_thickness() {
        let door = |axes: [V3; 3], motion: Motion| Door {
            name: "d".into(), model: "d".into(), model_index: 0, origin: [0.0; 3], axes, motion, seconds: 0.5,
            open_sound: String::new(), close_sound: String::new(), portal: None, rooms: vec![], center_local: [0.0; 3], thin_axis: 2, ray_body: RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
            leaf: Default::default(),
        };
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        // Hinge on Y, the leaf along z: it faces along x
        assert_eq!(door(id, Motion::Swing { angle: 1.0 }).normal(), [1.0, 0.0, 0.0]);
        // A model on its side, X up, the leaf along -z: it faces along its y
        let side = [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        assert_eq!(door(side, Motion::Swing { angle: 1.0 }).normal(), [1.0, 0.0, 0.0]);
        // A sliding leaf along x: it faces along z
        assert_eq!(door(id, Motion::Slide { dir: [1.0, 0.0, 0.0], distance: 100.0 }).normal(), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn a_leaf_covers_a_doorway_only_if_it_fills_it_and_stands_in_it() {
        assert!(covers(&leaf((0.0, 100.0), (0.0, 200.0), 50.0), &doorway(), 3.0));
        // A little short at the sides or the top is the frame's gap
        assert!(covers(&leaf((1.0, 99.0), (0.0, 198.0), 51.0), &doorway(), 3.0));
        // Narrower, or lower, and the room behind shows round it
        assert!(!covers(&leaf((10.0, 90.0), (0.0, 200.0), 50.0), &doorway(), 3.0));
        assert!(!covers(&leaf((0.0, 100.0), (0.0, 185.0), 50.0), &doorway(), 3.0));
        assert!(!covers(&[], &doorway(), 3.0));
        // Set back in the doorway, the reveals show beside it, on either side of the plane
        assert!(!covers(&leaf((0.0, 100.0), (0.0, 200.0), 59.0), &doorway(), 3.0));
        assert!(!covers(&leaf((0.0, 100.0), (0.0, 200.0), 41.0), &doorway(), 3.0));
        // A handle is not the leaf: it neither fills the doorway nor sets how far back the leaf is
        let mut with_handle = leaf((0.0, 100.0), (0.0, 200.0), 50.0);
        with_handle.extend(leaf((80.0, 90.0), (90.0, 100.0), 40.0));
        assert!(covers(&with_handle, &doorway(), 3.0));
        assert!(!covers(&leaf((80.0, 90.0), (90.0, 100.0), 50.0), &doorway(), 3.0));
        // Two leaves cover it together
        let mut pair = leaf((0.0, 50.0), (0.0, 200.0), 50.0);
        pair.extend(leaf((50.0, 100.0), (0.0, 200.0), 50.0));
        assert!(covers(&pair, &doorway(), 3.0));
        // A doorway turned about, in the plane x = z, is judged along its own width
        let turn = |p: &V3| [p[0] * 0.7071, p[1], p[0] * 0.7071];
        let turned: Vec<V3> = doorway().iter().map(turn).collect();
        let part = |x: (f32, f32)| -> Vec<[V3; 3]> { leaf(x, (0.0, 200.0), 0.0).iter().map(|t| t.map(|p| turn(&p))).collect() };
        assert!(covers(&part((0.0, 100.0)), &turned, 3.0));
        assert!(!covers(&part((0.0, 80.0)), &turned, 3.0));
        // A portal lying flat is left to the old rule
        assert!(covers(&[], &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]], 3.0));
    }

    #[test]
    fn only_a_covering_door_blocks_for_drawing() {
        assert_eq!(blocked_for_drawing(&[true, true, false, false], &[true, false, true, false], &[]), [true, false, false, false]);
    }

    // What is between the eye and a leaf is in front of it; what is beyond it, beside it, or level
    // with the eye's side of nothing is not
    #[test]
    fn what_stands_between_the_eye_and_a_leaf_is_in_front_of_it() {
        // A leaf 100 wide (x), 200 high (y), 4 thick (z) round the plane z = 0, shut, axes as the world's
        let door = Door { name: String::new(), model: String::new(), model_index: 0, origin: [0.0; 3], axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            motion: Motion::Slide { dir: [1.0, 0.0, 0.0], distance: 100.0 }, seconds: 0.5, open_sound: String::new(), close_sound: String::new(),
            portal: None, rooms: vec![], center_local: [50.0, 100.0, 0.0], thin_axis: 2, ray_body: RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(), leaf: Default::default() };
        let leaf = ([0.0, 0.0, -2.0], [100.0, 200.0, 2.0]);
        let eye = [50.0, 160.0, -300.0];
        // A puff on the near face, and one halfway to the eye: in front
        assert!(in_front_of_leaf(&door, 0.0, leaf, eye, [50.0, 120.0, -3.0]));
        assert!(in_front_of_leaf(&door, 0.0, leaf, eye, [40.0, 140.0, -150.0]));
        // Behind the leaf (in the room beyond), or off to its side: not
        assert!(!in_front_of_leaf(&door, 0.0, leaf, eye, [50.0, 120.0, 80.0]));
        assert!(!in_front_of_leaf(&door, 0.0, leaf, eye, [400.0, 120.0, -100.0]));
        // Behind the eye: the line from the eye through it goes away from the leaf
        assert!(!in_front_of_leaf(&door, 0.0, leaf, eye, [50.0, 160.0, -400.0]));
        // Slid open out of the way, the same spot is in front of nothing
        assert!(!in_front_of_leaf(&door, 1.0, leaf, eye, [50.0, 120.0, -3.0]));
    }

    // A shut door seen through (BT02's paper doors) leaves the room beyond drawn
    #[test]
    fn a_shut_door_seen_through_does_not_block_drawing() {
        assert_eq!(blocked_for_drawing(&[true, true, true], &[true, true, false], &[false, true, true]), [true, false, false]);
        let door = |portal: Option<usize>| Door { name: String::new(), model: String::new(), model_index: 0, origin: [0.0; 3], axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            motion: Motion::Swing { angle: 1.0 }, seconds: 0.5, open_sound: String::new(), close_sound: String::new(), portal, rooms: vec![], center_local: [0.0; 3], thin_axis: 2, ray_body: RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(), leaf: Default::default() };
        // A pair in portal 1, one leaf seen through; an opaque door in portal 0; one in no portal
        let doors = [door(Some(1)), door(Some(1)), door(Some(0)), door(None)];
        assert_eq!(see_through_portals(3, &doors, &[false, true, false, true]), [false, true, false]);
    }

    // cl01's door 402_door01 stands 9 units behind its doorway's plane. Shut, room 402 was left out,
    // and with it the doorway's reveals, so the sky showed beside the leaf.
    #[test]
    fn cl01_door_402_stands_back_from_its_doorway_but_rm11_doors_are_flush() {
        let Some(map) = load("data/map/cl01/cl01.map") else { return };
        let doors = doors(&map);
        let covered = covered_portals(&map, &doors);
        let door = doors.iter().find(|d| d.name == "402_door01").expect("the door");
        let portal = door.portal.expect("it is in a doorway");
        assert!(!covered[portal], "the leaf is set back from the doorway");
        let blocked: Vec<bool> = (0..covered.len()).map(|p| p == portal).collect();
        assert!(!blocked_for_drawing(&blocked, &covered, &[])[portal]);
        // From room 401, the shut door's room is left out by the sight rule, and drawn by the
        // drawing rule
        let vis = crate::visibility::Visibility::new(&map);
        let everywhere = |_: [f32; 3]| [0.0, 0.0, 0.0, 1.0];
        let eye = [25528.0, 33842.0, 33777.0];
        let beside = |blocked: &[bool]| -> Vec<u32> { vis.plan(&map, 401, &[], eye, blocked, &everywhere).children.iter().map(|c| c.room).collect() };
        assert!(!beside(&blocked).contains(&402), "sight is stopped by the shut door");
        assert!(beside(&blocked_for_drawing(&blocked, &covered, &[])).contains(&402), "the room shows round the leaf");

        // On rm11 the doors stand in their doorways' planes, so drawing is as before
        let Some(map) = load("data/map/rm11/rm11.map") else { return };
        let doors = super::doors(&map);
        let covered = covered_portals(&map, &doors);
        let open: Vec<_> = doors.iter().filter_map(|d| d.portal.filter(|&p| !covered[p]).map(|p| (d.name.as_str(), map.portals.portals[p].name.as_str()))).collect();
        assert!(open.is_empty(), "doors that leave gaps on rm11: {open:?}");
    }

    #[test]
    fn a_swinging_door_turns_about_its_hinge() {
        let door = Door {
            name: "d".into(), model: "d".into(), model_index: 0,
            origin: [100.0, 0.0, 200.0],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            motion: Motion::Swing { angle: std::f32::consts::FRAC_PI_2 },
            seconds: 0.5, open_sound: String::new(), close_sound: String::new(), portal: None, rooms: vec![], center_local: [0.0; 3], thin_axis: 2, ray_body: RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
            leaf: Default::default(),
        };
        // Closed, the free end (120 along z) is where it says
        assert_eq!(door.place([0.0, 0.0, 120.0], 0.0), [100.0, 0.0, 320.0]);
        // Open a quarter turn, it points along the x axis instead; the hinge stays put
        let end = door.place([0.0, 0.0, 120.0], 1.0);
        assert!((end[0] - 220.0).abs() < 0.01 && (end[2] - 200.0).abs() < 0.01, "{end:?}");
        assert_eq!(door.place([0.0, 50.0, 0.0], 1.0), [100.0, 50.0, 200.0]);
        // The matrix does the same as place
        let m = door.matrix(1.0);
        let by_matrix = [m[8] * 120.0 + m[12], m[9] * 120.0 + m[13], m[10] * 120.0 + m[14]];
        assert!((by_matrix[0] - end[0]).abs() < 0.01 && (by_matrix[2] - end[2]).abs() < 0.01);
    }

    #[test]
    fn unplace_undoes_place_for_every_motion_and_angle() {
        let swing = |axes| Door {
            name: "d".into(), model: "d".into(), model_index: 0, origin: [100.0, 5.0, 200.0], axes,
            motion: Motion::Swing { angle: 1.7 }, seconds: 0.5, open_sound: String::new(), close_sound: String::new(), portal: None, rooms: vec![], center_local: [0.0; 3], thin_axis: 2, ray_body: RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
            leaf: Default::default(),
        };
        let upright = swing([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        let on_its_side = swing([[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]]);
        let slide = Door { motion: Motion::Slide { dir: [0.0, 0.0, 1.0], distance: 90.0 }, ..upright.clone() };
        for door in [upright, on_its_side, slide] {
            for open in [0.0, 0.3, 1.0] {
                let p = [12.0, 34.0, -56.0];
                let back = door.unplace(door.place(p, open), open);
                assert!((0..3).all(|k| (back[k] - p[k]).abs() < 1e-3), "{:?} at {open}: {back:?}", door.motion);
            }
        }
    }

    #[test]
    fn a_door_lying_on_its_side_turns_about_the_axis_that_points_up() {
        // The model's X axis is up in the world, like rm06's 04_door03, and its leaf runs
        // along local -z (to world -z here)
        let door = Door {
            name: "d".into(), model: "d".into(), model_index: 0,
            origin: [100.0, 0.0, 200.0],
            axes: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            motion: Motion::Swing { angle: -std::f32::consts::FRAC_PI_2 },
            seconds: 0.5, open_sound: String::new(), close_sound: String::new(), portal: None, rooms: vec![], center_local: [0.0; 3], thin_axis: 2, ray_body: RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
            leaf: Default::default(),
        };
        assert_eq!(door.hinge(), 0);
        // The free end stays at the hinge's height and the hinge stays put
        let end = door.place([0.0, 0.0, -95.0], 1.0);
        assert!((end[1] - 0.0).abs() < 0.01, "{end:?}");
        assert!((end[0] - 195.0).abs() < 0.01 && (end[2] - 200.0).abs() < 0.01, "{end:?}");
        assert_eq!(door.place([130.0, 0.0, 0.0], 1.0), [100.0, 130.0, 200.0]);
        // Its partner, mirrored, swings to the same side
        let partner = Door { origin: [100.0, 0.0, 10.0], axes: [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
            motion: Motion::Swing { angle: std::f32::consts::FRAC_PI_2 }, ..door.clone() };
        let end = partner.place([0.0, 0.0, -95.0], 1.0);
        assert!((end[0] - 195.0).abs() < 0.01 && (end[2] - 10.0).abs() < 0.01, "{end:?}");
    }

    #[test]
    fn rm06_double_doors_in_room_4_have_their_hinges_up() {
        let Some(map) = load("data/map/rm06/rm06.map") else { return };
        let doors = doors(&map);
        let tipped: Vec<_> = doors.iter().filter(|d| d.name.starts_with("04_door")).collect();
        assert_eq!(tipped.len(), 4);
        for d in tipped {
            assert_eq!(d.hinge(), 0, "{}", d.name);
            // Fully open, the leaf's free end is still as high as when it is closed
            let free = [0.0, 0.0, -95.0];
            assert!((d.place(free, 1.0)[1] - d.place(free, 0.0)[1]).abs() < 0.01, "{}", d.name);
        }
        // Every other swinging door in the map turns about local Y
        assert!(doors.iter().filter(|d| !d.name.starts_with("04_door")).all(|d| d.hinge() == 1));
    }

    // cl01's double doors (the embassy's balcony doors, 301_door01 and 301_door02): each leaf is
    // half the doorway, its middle 60 units from the opening's. Neither was found in its doorway,
    // so a leaf swung out onto the balcony was drawn with room 301 alone, and room 1 drawn through
    // the doorway after it wiped it out there, leaving a slab hanging in the sky.
    #[test]
    fn both_leaves_of_cl01s_double_doors_are_in_their_doorway() {
        let Some(map) = load("data/map/cl01/cl01.map") else { return };
        let doors = doors(&map);
        let portal_of = |name: &str| {
            let d = doors.iter().find(|d| d.name == name).unwrap_or_else(|| panic!("no door {name}"));
            d.portal.map(|p| map.portals.portals[p].name.clone())
        };
        for (a, b, portal) in [("301_door01", "301_door02", "pd301_01"), ("110_door01", "110_door02", ""), ("102_door02", "102_door03", "")] {
            let (pa, pb) = (portal_of(a), portal_of(b));
            assert!(pa.is_some() && pa == pb, "{a} in {pa:?}, {b} in {pb:?}");
            assert!(portal.is_empty() || pa.as_deref() == Some(portal), "{a} in {pa:?}");
        }
        // The doorway is shut only with both leaves shut
        let p = doors.iter().find(|d| d.name == "301_door01").and_then(|d| d.portal).unwrap();
        let pair: Vec<usize> = doors.iter().enumerate().filter(|(_, d)| d.portal == Some(p)).map(|(i, _)| i).collect();
        assert_eq!(pair.len(), 2);
        let mut states = vec![DoorState::default(); doors.len()];
        assert!(portal_shut(&doors, &states, p));
        states[pair[1]].open = 0.5;
        assert!(!portal_shut(&doors, &states, p));
        // A single door's doorway did not change: 402_door01 is still in its own
        let single = doors.iter().find(|d| d.name == "402_door01").and_then(|d| d.portal).unwrap();
        assert_eq!(doors.iter().filter(|d| d.portal == Some(single)).count(), 1);
    }

    // A single leaf standing in a wide opening is not taken for that opening's door: only a pair
    // of leaves sharing one is
    #[test]
    fn a_single_leaf_in_a_wide_opening_keeps_out_of_it() {
        for (path, name) in [("data/map/k01/k01.map", "260_door"), ("data/map/k01/k01.map", "253_door01"), ("data/map/cl11/cl11.map", "16_doorwd_fncy_brshndl01"), ("data/map/zm02/zm02.map", "21_doorfrontgate")] {
            let Some(map) = load(path) else { continue };
            let doors = doors(&map);
            let door = doors.iter().find(|d| d.name.eq_ignore_ascii_case(name)).unwrap_or_else(|| panic!("no door {name} in {path}"));
            let Some(p) = door.portal else { continue };
            let c = &map.portals.portals[p].coordinates;
            let n = c.len() as f32;
            let middle = [c.iter().map(|v| v.x).sum::<f32>() / n, c.iter().map(|v| v.y).sum::<f32>() / n, c.iter().map(|v| v.z).sum::<f32>() / n];
            let at = door.center(0.0);
            let off = ((middle[0] - at[0]).powi(2) + (middle[1] - at[1]).powi(2) + (middle[2] - at[2]).powi(2)).sqrt();
            assert!(off <= PORTAL_MATCH, "{name} in {path} is put in {} {off:.0} units off its middle", map.portals.portals[p].name);
        }
    }

    #[test]
    fn a_door_opens_in_its_time() {
        let door = Door {
            name: "d".into(), model: "d".into(), model_index: 0, origin: [0.0; 3],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            motion: Motion::Swing { angle: 1.0 }, seconds: 0.5,
            open_sound: String::new(), close_sound: String::new(), portal: None, rooms: vec![], center_local: [0.0; 3], thin_axis: 2, ray_body: RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
            leaf: Default::default(),
        };
        let mut s = DoorState { open: 0.0, opening: true, ..DoorState::default() };
        assert!(s.advance(&door, 0.25) && (s.open - 0.5).abs() < 1e-6);
        assert!(s.advance(&door, 1.0) && s.open == 1.0);
        assert!(!s.advance(&door, 1.0));
        s.opening = false;
        assert!(!s.closed());
        while s.advance(&door, 0.1) {}
        assert!(s.closed());
    }

    /// A door that swings a quarter turn in half a second, as `a_door_opens_in_its_time` has
    fn quarter_turn(angle: f32) -> Door {
        Door {
            name: "d".into(), model: "d".into(), model_index: 0, origin: [0.0; 3],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            motion: Motion::Swing { angle }, seconds: 0.5,
            open_sound: String::new(), close_sound: String::new(), portal: None, rooms: vec![], center_local: [0.0; 3], thin_axis: 2, ray_body: RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
            leaf: Default::default(),
        }
    }

    /// Steps of a sixtieth of a second for `seconds`
    fn run(s: &mut DoorState, door: &Door, seconds: f32) {
        for _ in 0..(seconds * 60.0).round() as usize {
            s.advance(door, 1.0 / 60.0);
        }
    }

    #[test]
    fn a_door_aimed_part_open_stops_there() {
        let door = quarter_turn(std::f32::consts::FRAC_PI_2);
        let mut s = DoorState::default();
        s.set_aim(0.25);
        assert!(s.opening);
        run(&mut s, &door, door.seconds);
        assert_eq!(s.open, 0.25);
        run(&mut s, &door, 2.0);
        assert_eq!(s.open, 0.25, "it stays where it was aimed");
        assert!(!s.advance(&door, 1.0 / 60.0));
        assert!(!s.closed());
    }

    #[test]
    fn a_door_aimed_shut_closes_and_counts_closed() {
        let door = quarter_turn(std::f32::consts::FRAC_PI_2);
        let mut s = DoorState::default();
        s.set_aim(0.25);
        run(&mut s, &door, door.seconds);
        s.set_aim(0.0);
        assert!(!s.opening);
        run(&mut s, &door, door.seconds);
        assert_eq!(s.open, 0.0);
        assert!(s.closed());
    }

    #[test]
    fn a_door_aimed_down_from_fully_open_moves_down_and_stops_at_the_aim() {
        let door = quarter_turn(std::f32::consts::FRAC_PI_2);
        let mut s = DoorState { open: 1.0, opening: true, ..DoorState::default() };
        s.set_aim(0.25);
        // Part open is still opening, but the way is down, toward the aim
        assert!(s.opening);
        assert!(s.advance(&door, 1.0 / 60.0) && s.open < 1.0);
        run(&mut s, &door, door.seconds);
        assert_eq!(s.open, 0.25);
        // An aim out of range is held to it
        s.set_aim(3.0);
        assert_eq!(s.aim, Some(1.0));
        s.set_aim(-1.0);
        assert_eq!((s.aim, s.opening), (Some(0.0), false));
    }

    #[test]
    fn heading_all_the_way_drops_the_aim() {
        let door = quarter_turn(std::f32::consts::FRAC_PI_2);
        let mut s = DoorState::default();
        s.set_aim(0.25);
        run(&mut s, &door, door.seconds);
        s.head(true);
        assert_eq!(s.aim, None);
        run(&mut s, &door, door.seconds);
        assert_eq!(s.open, 1.0);
    }

    #[test]
    fn only_a_door_not_going_all_the_way_open_wants_opening() {
        let at = |open: f32, opening: bool, aim: Option<f32>| DoorState { open, opening, aim, ..DoorState::default() }.wants_opening();
        // As before aims: shut or closing wants it, opening does not, fully open does not
        assert!(at(0.0, false, None) && at(0.5, false, None));
        assert!(!at(0.5, true, None) && !at(1.0, true, None) && !at(1.0, false, None));
        // Aimed short of open wants it; aimed all the way open is already going there
        assert!(at(0.25, true, Some(0.25)) && at(0.0, false, Some(0.0)));
        assert!(!at(0.25, true, Some(1.0)));
        assert!(!at(1.0, true, Some(0.25)));
    }

    #[test]
    fn counts_shut_is_below_half() {
        let at = |open: f32| DoorState { open, opening: true, ..DoorState::default() };
        assert!(counts_shut(&at(0.49)));
        assert!(!counts_shut(&at(0.5)));
        assert!(counts_shut(&DoorState::default()));
        assert_eq!(SHUT_BELOW, 0.5);
    }

    #[test]
    fn crack_amount_turns_a_swinging_leaf_25_degrees() {
        let quarter = 90.0f32.to_radians();
        assert!((crack_amount(&quarter_turn(quarter)) - 25.0 / 90.0).abs() < 1e-6);
        assert!((crack_amount(&quarter_turn(-quarter)) - 25.0 / 90.0).abs() < 1e-6);
        // A leaf that turns less than that opens all the way
        assert_eq!(crack_amount(&quarter_turn(10.0f32.to_radians())), 1.0);
        let slide = Door { motion: Motion::Slide { dir: [1.0, 0.0, 0.0], distance: 100.0 }, ..quarter_turn(quarter) };
        assert_eq!(crack_amount(&slide), 0.15);
    }

    // Every door of RM15 runs all the way open and all the way shut, in the time its record gives
    #[test]
    fn rm15_doors_run_all_the_way_open_and_shut() {
        let Some(map) = load("data/map/rm15/rm15.map") else { return };
        let doors = doors(&map);
        assert!(!doors.is_empty());
        for d in &doors {
            let mut s = DoorState { open: 0.0, opening: true, ..DoorState::default() };
            run(&mut s, d, d.seconds + 0.05);
            assert_eq!(s.open, 1.0, "{} opens to {}", d.name, s.open);
            s.head(false);
            run(&mut s, d, d.seconds + 0.05);
            assert_eq!(s.open, 0.0, "{} shuts to {}", d.name, s.open);
        }
    }

    #[test]
    fn rm11_doors_are_swinging_doors_in_their_doorways() {
        let Some(map) = load("data/map/rm11/rm11.map") else { return };
        let doors = doors(&map);
        assert!(doors.len() >= 50, "{} doors", doors.len());
        assert!(doors.iter().all(|d| matches!(d.motion, Motion::Swing { .. })));
        // The angles are quarter turns, and they take half a second
        assert!(doors.iter().all(|d| match d.motion {
            Motion::Swing { angle } => (angle.abs() - 1.57).abs() < 0.01,
            _ => false,
        }));
        assert!(doors.iter().all(|d| (d.seconds - 0.5).abs() < 0.01));
        // Nearly every door lines up with a portal
        let lined_up = doors.iter().filter(|d| d.portal.is_some()).count();
        assert!(lined_up * 10 >= doors.len() * 9, "{lined_up} of {} doors have a portal", doors.len());
    }

    #[test]
    fn rm02_has_sliding_doors_that_slide_along_their_width() {
        let Some(map) = load("data/map/rm02/rm02.map") else { return };
        let doors = doors(&map);
        let slides: Vec<_> = doors.iter().filter(|d| matches!(d.motion, Motion::Slide { .. })).collect();
        assert!(!slides.is_empty() && slides.len() < doors.len(), "{} slides of {}", slides.len(), doors.len());
        for d in slides {
            let Motion::Slide { dir, distance } = d.motion else { unreachable!() };
            assert!((distance - 115.0).abs() < 0.01);
            // Along the leaf's own width, so a wall can hold it
            let along = d.axes[0];
            assert!((dir[0] * along[0] + dir[1] * along[1] + dir[2] * along[2]).abs() > 0.99);
            // Open, the leaf has left the doorway by its distance
            let (closed, open) = (d.place([0.0; 3], 0.0), d.place([0.0; 3], 1.0));
            let moved = ((open[0] - closed[0]).powi(2) + (open[2] - closed[2]).powi(2)).sqrt();
            assert!((moved - 115.0).abs() < 0.01);
        }
    }

    // A sliding door goes the way its record's last three numbers point, in the world, whatever
    // way its model is laid out: rm02's along their width (local x), BT02's shoji panels along
    // local z, cl16's blast doors straight up, ep04's at a slant
    #[test]
    fn a_sliding_door_goes_the_way_its_record_points() {
        for path in ["data/map/BT02/bt02.map", "data/map/rm02/rm02.map", "data/map/cl16/cl16.map", "data/map/ep04/ep04.map"] {
        let Some(map) = load(path) else { continue };
        let doors = doors(&map);
        for d in &map.dynamic_objects.dynamic_objects {
            let DynamicObjectKind::RepeatableTouchplate { animation_type, direction, distance, velocity, .. } = &d.kind else { continue };
            if animation_type != "oneTimeTranslation" {
                continue;
            }
            let door = doors.iter().find(|x| x.name == d.section_name).expect("the door");
            let way = [direction.z, *distance, *velocity];
            let n = (way[0] * way[0] + way[1] * way[1] + way[2] * way[2]).sqrt();
            let Motion::Slide { dir, distance } = door.motion else { panic!("{} does not slide", door.name) };
            // cl16's 404_adoor21 has no direction and no amount: it does not move
            let want = if n > 1e-6 { way.map(|w| w / n) } else { [0.0; 3] };
            assert!((0..3).all(|k| (dir[k] - want[k]).abs() < 1e-4), "{}: {dir:?} for {way:?}", door.name);
            assert_eq!(distance, direction.y, "{}", door.name);
        }
        }
        // cl16's 01_adoor01 rises by 125 at 50 a second
        let Some(map) = load("data/map/cl16/cl16.map") else { return };
        let doors = doors(&map);
        let d = doors.iter().find(|d| d.name == "01_adoor01").expect("the blast door");
        let (shut, open) = (d.center(0.0), d.center(1.0));
        assert!((open[1] - shut[1] - 125.0).abs() < 0.01 && (open[0] - shut[0]).abs() < 0.01 && (open[2] - shut[2]).abs() < 0.01, "{shut:?} to {open:?}");
        assert!((d.seconds - 2.5).abs() < 0.01);
    }

    // BT02's room 415: the Japanese pavilion's shoji panels part along their walls. 415_door04 and
    // 415_door041 have their models laid along local z, and once slid out along local x, into the
    // room, where they stood free, took bullets and blocked the way.
    #[test]
    fn bt02_shoji_panels_slide_along_their_walls() {
        let Some(map) = load("data/map/BT02/bt02.map") else { return };
        let doors = doors(&map);
        let door = |name: &str| doors.iter().find(|d| d.name == name).unwrap_or_else(|| panic!("no door {name}"));
        // (name, which way it parts in the world)
        for (name, way) in [("415_door04", [0.0, 0.0, 1.0]), ("415_door041", [0.0, 0.0, -1.0]), ("415_door03", [-1.0, 0.0, 0.0]),
            ("415_door031", [1.0, 0.0, 0.0]), ("415_door01", [1.0, 0.0, 0.0]), ("415_door011", [-1.0, 0.0, 0.0])] {
            let d = door(name);
            assert_eq!(d.portal.map(|p| map.portals.portals[p].name.as_str()), Some("pd415_404"), "{name}");
            let (shut, open) = (d.center(0.0), d.center(1.0));
            let moved: V3 = std::array::from_fn(|k| open[k] - shut[k]);
            assert!((0..3).all(|k| (moved[k] - way[k] * 100.0).abs() < 0.01), "{name} moves {moved:?}");
            // It stays in its wall: its face does not move across
            let n = d.normal();
            let across = moved[0] * n[0] + moved[1] * n[1] + moved[2] * n[2];
            assert!(across.abs() < 0.01, "{name} leaves its wall by {across}");
            // The face is across the leaf's thinnest side (12.5 units)
            let leaf: Vec<V3> = leaf_triangles(d).into_iter().flat_map(|(t, _)| t).map(|p| d.place(p, 0.0)).collect();
            let depth = leaf.iter().map(|p| p[0] * n[0] + p[1] * n[1] + p[2] * n[2]).fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
            assert!(depth.1 - depth.0 < 13.0, "{name} is {} thick along {n:?}", depth.1 - depth.0);
        }
    }

    #[test]
    fn a_sliding_leafs_face_is_across_its_run_and_up() {
        // A leaf whose model is thinnest along `thin`
        let door = |thin: usize, dir: V3| Door {
            name: "d".into(), model: "d".into(), model_index: 0, origin: [0.0; 3], axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            motion: Motion::Slide { dir, distance: 100.0 }, seconds: 0.5,
            open_sound: String::new(), close_sound: String::new(), portal: None, rooms: vec![], center_local: [0.0; 3], thin_axis: thin, ray_body: RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
            leaf: Default::default(),
        };
        // Laid along x (thin along z), sliding along x, like rm02's: it faces along z and runs along x
        assert_eq!(door(2, [1.0, 0.0, 0.0]).normal(), [0.0, 0.0, 1.0]);
        assert_eq!(door(2, [1.0, 0.0, 0.0]).run_axis(), 0);
        // Laid along z (thin along x), sliding along z, like BT02's shoji: it faces along x and runs along z
        assert_eq!(door(0, [0.0, 0.0, -1.0]).normal(), [1.0, 0.0, 0.0]);
        assert_eq!(door(0, [0.0, 0.0, -1.0]).run_axis(), 2);
        // Rising, like cl16's blast doors (thin along x): it still runs along z, across its doorway
        assert_eq!(door(0, [0.0, 1.0, 0.0]).normal(), [1.0, 0.0, 0.0]);
        assert_eq!(door(0, [0.0, 1.0, 0.0]).run_axis(), 2);
    }

    #[test]
    fn a_doors_ray_body_is_its_3d_collision_type() {
        assert_eq!(RayBody::of("box"), RayBody::Box);
        assert_eq!(RayBody::of("polygon"), RayBody::Polygon);
        assert_eq!(RayBody::of("none"), RayBody::None);
        assert_eq!(RayBody::of(""), RayBody::None);
    }

    #[test]
    fn each_penetration_type_has_the_games_resistance() {
        let table = [("hollowThinWood", 300.0), ("solidThinWood", 400.0), ("hollowThickWood", 325.0), ("solidThickWood", 500.0),
            ("hollowThinMetal", 400.0), ("solidThinMetal", 700.0), ("hollowThickMetal", 800.0), ("solidThickMetal", 1000.0), ("NONE", 0.0)];
        for (name, r) in table {
            assert_eq!(resistance(name), r, "{name}");
            assert_eq!(resistance(&name.to_ascii_uppercase()), r, "{name} in capitals");
        }
    }

    #[test]
    fn a_bullet_goes_through_with_what_the_door_leaves_it() {
        // 9mm FMJ at 5 m (203 left) against thin hollow wood: 203 - 300 x 0.26 = 125
        assert_eq!(pierces(203.0, 300.0, 0.26).map(|l| l.round()), Some(125.0));
        // 9mm JHP (541) stops: 541 - 300 x 3 is below 0
        assert_eq!(pierces(541.0, 300.0, 3.0), None);
        // Just enough is not enough: it must have more than the door takes
        assert_eq!(pierces(600.0, 300.0, 2.0), None);
        // A door of no penetration type takes nothing
        assert_eq!(pierces(5.0, 0.0, 3.0), Some(5.0));
    }

    // BT02's paper (shoji) leaves in room 415: a box to rays, thin hollow wood
    #[test]
    fn bt02s_paper_doors_are_boxes_of_thin_hollow_wood() {
        let Some(level) = load("data/map/BT02/bt02.map") else { return };
        let all = doors(&level);
        let shoji: Vec<&Door> = all.iter().filter(|d| d.name.starts_with("415_door")).collect();
        assert_eq!(shoji.len(), 6, "{:?}", all.iter().map(|d| &d.name).collect::<Vec<_>>());
        for d in shoji {
            assert_eq!((d.ray_body, d.resistance), (RayBody::Box, 300.0), "{}", d.name);
        }
    }

    /// Every dynamic object of every level, counted by penetration type and by 3D collision type,
    /// with an example of each, and what a rifle's and a pistol's rounds do against each type
    #[test]
    #[ignore]
    fn door_census() {
        use std::collections::BTreeMap;
        let mut files: Vec<std::path::PathBuf> = Vec::new();
        let mut dirs = vec![std::path::PathBuf::from("data/map")];
        while let Some(dir) = dirs.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() { dirs.push(p) } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("map")) { files.push(p) }
            }
        }
        let mut seen = std::collections::HashSet::new();
        files.retain(|p| std::fs::canonicalize(p).is_ok_and(|c| seen.insert(c)));
        files.sort();
        // (kind, what) -> (count, example)
        let mut by_pen: BTreeMap<(String, String), (usize, String)> = BTreeMap::new();
        let mut by_3d: BTreeMap<(String, String), (usize, String)> = BTreeMap::new();
        let mut levels = 0;
        for f in &files {
            let Ok(level) = map::read(f) else { println!("unreadable: {}", f.display()); continue };
            levels += 1;
            for d in &level.dynamic_objects.dynamic_objects {
                let (kind, common) = match &d.kind {
                    DynamicObjectKind::RepeatableTouchplate { common, .. } => ("door", common),
                    DynamicObjectKind::Dynamic { common, .. } => ("dynamic", common),
                    DynamicObjectKind::Animation { common, .. } => ("animation", common),
                    _ => continue,
                };
                let example = format!("{} {}", f.display(), d.section_name);
                let e = by_pen.entry((kind.into(), common.penetration_type.clone())).or_insert((0, example.clone()));
                e.0 += 1;
                let e = by_3d.entry((kind.into(), common.collision_type_3d.clone())).or_insert((0, example));
                e.0 += 1;
            }
            // The doors built: a polygon leaf's faces that bullets or grenades pass, a leaf seen
            // through (a face blended by its alpha), and the .tga materials blended by their alpha
            let Ok(cxp) = crate::cxp::TextureProperties::load() else { continue };
            let texture = |m: usize| level.materials.materials.get(m).map(|m| m.filename.clone()).unwrap_or_default();
            for d in doors(&level) {
                let faces = leaf_triangles(&d);
                let mut materials: Vec<usize> = faces.iter().map(|(_, m)| *m).collect();
                materials.sort();
                materials.dedup();
                if d.ray_body == RayBody::Polygon {
                    let passes: Vec<String> = materials.iter().filter_map(|&m| {
                        let p = cxp.of_material(&texture(m))?;
                        (p.gun_pass || p.grenade_pass).then(|| format!("{} gun {} grenade {}", texture(m), p.gun_pass, p.grenade_pass))
                    }).collect();
                    println!("census polygon | {} {} | {} faces | passes: {}", f.display(), d.name, faces.len(), if passes.is_empty() { "none".to_string() } else { passes.join(", ") });
                }
                let blended: Vec<String> = materials.iter().map(|&m| texture(m)).filter(|t| cxp.of_material(t).is_some_and(|p| p.alpha_blend)).collect();
                if !blended.is_empty() {
                    println!("census seen-through | {} {} | {:?} | {}", f.display(), d.name, d.ray_body, blended.join(", "));
                }
            }
            for m in &level.materials.materials {
                let tga = m.filename.to_ascii_lowercase().ends_with(".tga");
                if tga && cxp.of_material(&m.filename).is_some_and(|p| p.alpha_blend) {
                    println!("census alphablend-tga | {} | {} | emissive {} | two-sided {}", f.display(), m.filename, m.emissive_strength, m.two_sided);
                }
            }
        }
        println!("census: {levels} levels of {} files", files.len());
        for ((kind, pen), (n, ex)) in &by_pen {
            println!("census pen | {kind} | {pen} | {n} | resistance {} | {ex}", resistance(pen));
        }
        for ((kind, c3), (n, ex)) in &by_3d {
            println!("census 3d | {kind} | {c3} | {n} | {:?} | {ex}", RayBody::of(c3));
        }
        let Ok(g) = crate::gfcm::read(Path::new("data/kit/gfcm.txt")) else { return };
        let mut types: Vec<&String> = by_pen.keys().map(|(_, p)| p).collect();
        types.sort();
        types.dedup();
        for name in ["5.56x45mm(FMJ)", "5.56x45mm(JHP)", "9mmP(FMJ)", "9mmP(JHP)"] {
            let a = g.ammo(name, false).unwrap();
            for m in [5.0, 20.0] {
                let e = crate::gfcm::Gunfire::energy(a, m);
                let row: Vec<String> = types.iter().map(|t| match pierces(e, resistance(t), a.penetration) {
                    Some(left) => format!("{t} passes {left:.0}"),
                    None => format!("{t} stops ({:.0})", e - resistance(t) * a.penetration),
                }).collect();
                println!("census ammo | {name} x{} | {m} m | energy {e:.0} | {}", a.penetration, row.join(" | "));
            }
        }
    }
}

#[cfg(test)]
mod attachments {
    use super::*;

    // A door's record names the objects that move with its leaf: BT03's glass doors carry their glass
    #[test]
    fn a_doors_glass_is_its_attachment() {
        let path = "data/map/BT03/BT03.map";
        if !std::path::Path::new(path).exists() { return; }
        let map = map::read(std::path::Path::new(path)).expect("map loads");
        let d = doors(&map).into_iter().find(|d| d.name == "408_doorglass1").expect("the door");
        let names: Vec<&str> = d.attachments.iter().map(|&i| map.geometries.objects[i].name.as_str()).collect();
        assert!(names.iter().any(|n| n.eq_ignore_ascii_case("408_doorglass1glass0")), "{names:?}");
    }

    #[test]
    fn automatic_door_keeps_none_sound_silent_and_touchplate_filters_match_name() {
        assert_eq!(AUTO_FLAG, 0x4);
        assert_eq!(sound_named_for("NONE", true, false), Some(OPEN_SOUND.to_string()));
        assert_eq!(sound_named_for("NONE", false, false), Some(CLOSE_SOUND.to_string()));
        assert_eq!(sound_named_for("NONE", true, true), None);
        assert_eq!(sound_named_for("NONE", false, true), None);
        assert_eq!(sound_named_for("E_dprsop.wav", true, true), Some("E_dprsop.wav".to_string()));
        assert_eq!(Touchplate::filter_for("01_adtplate01"), TouchFilter::All);
        assert_eq!(Touchplate::filter_for("01_adtplateteam01"), TouchFilter::Team);
        assert_eq!(Touchplate::filter_for("101_adtplatevehicle01"), TouchFilter::Vehicle);
    }

    #[test]
    fn touchplate_containment_handles_rotation_y_overlap_and_dead_bodies() {
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        // Axis-aligned plate with cl16-style y=[0, 25]
        let plate = Touchplate {
            name: "p".into(), origin: [100.0, 0.0, 200.0], axes: id,
            min: [-50.0, 0.0, -50.0], max: [50.0, 25.0, 50.0],
            filter: TouchFilter::All, doors: vec![0],
        };
        assert!(plate.contains_actor([100.0, 0.0, 200.0], [100.0, 165.0, 200.0]));
        // X/Z half-open [min, max)
        assert!(plate.contains_actor([50.0, 0.0, 150.0], [50.0, 165.0, 150.0]));
        assert!(!plate.contains_actor([150.0, 0.0, 200.0], [150.0, 165.0, 200.0]));
        // Floor above or below rejected
        assert!(!plate.contains_actor([100.0, 300.0, 200.0], [100.0, 465.0, 200.0]));
        assert!(!plate.contains_actor([100.0, -300.0, 200.0], [100.0, -135.0, 200.0]));
        // Dead body resting on plate (eye == feet) still holds it depressed
        assert!(plate.contains_actor([100.0, 0.0, 200.0], [100.0, 0.0, 200.0]));

        // Flat y=[0, 0] plate (t01)
        let flat = Touchplate { min: [-40.0, 0.0, -40.0], max: [40.0, 0.0, 40.0], ..plate.clone() };
        assert!(flat.contains_actor([100.0, 0.0, 200.0], [100.0, 165.0, 200.0]));
        assert!(!flat.contains_actor([100.0, 20.0, 200.0], [100.0, 185.0, 200.0]));

        // Raised y=[40, 70] plate (k01 / td13): standing body interval [0, 165] overlaps [40, 70]
        let raised = Touchplate { min: [-40.0, 40.0, -40.0], max: [40.0, 70.0, 40.0], ..plate.clone() };
        assert!(raised.contains_actor([100.0, 0.0, 200.0], [100.0, 165.0, 200.0]));
        assert!(!raised.contains_actor([100.0, 100.0, 200.0], [100.0, 265.0, 200.0]));

        // Negative y=[-200, 0] plate (rm19)
        let neg = Touchplate { min: [-40.0, -200.0, -40.0], max: [40.0, 0.0, 40.0], ..plate.clone() };
        assert!(neg.contains_actor([100.0, 0.0, 200.0], [100.0, 165.0, 200.0]));
        assert!(!neg.contains_actor([100.0, 50.0, 200.0], [100.0, 215.0, 200.0]));

        // 90-degree rotated plate: local X along world +Z, local Z along world -X; elongated along local X [-100, 100], narrow along local Z [-20, 20]
        let rot = Touchplate {
            axes: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
            min: [-100.0, 0.0, -20.0], max: [100.0, 25.0, 20.0],
            ..plate
        };
        // Along world +Z by 80 -> local (80, 0, 0) inside; along world +X by 80 -> local (0, 0, -80) outside
        assert!(rot.contains_actor([100.0, 0.0, 280.0], [100.0, 165.0, 280.0]));
        assert!(!rot.contains_actor([180.0, 0.0, 200.0], [180.0, 165.0, 200.0]));
    }

    #[test]
    fn shipped_maps_load_touchplates_and_automatic_doors() {
        let cl16 = "data/map/cl16/cl16.map";
        if std::path::Path::new(cl16).exists() {
            let level = map::read(std::path::Path::new(cl16)).expect("cl16 loads");
            let ds = doors(&level);
            let ps = touchplates(&level, &ds);
            assert_eq!(ds.len(), 175);
            assert!(ds.iter().all(|d| d.auto));
            assert_eq!(ps.len(), 150);
            assert!(ps.iter().all(|p| (0..3).all(|k| p.min[k] <= p.max[k])), "bounds must be normalized");
            let p1 = ps.iter().find(|p| p.name.eq_ignore_ascii_case("01_adtplate01")).expect("01_adtplate01");
            assert_eq!(p1.doors.len(), 3, "3-leaf sliding door");
            assert_eq!(p1.filter, TouchFilter::All);
            let sealed = ds.iter().find(|d| d.name.eq_ignore_ascii_case("404_adoor21")).expect("404_adoor21");
            assert!(sealed.auto && sealed.start_locked);
            assert!(ps.iter().all(|p| !p.doors.iter().any(|&di| ds[di].name.eq_ignore_ascii_case("404_adoor21"))));
        }
        let rm09 = "data/map/rm09/rm09.map";
        if std::path::Path::new(rm09).exists() {
            let level = map::read(std::path::Path::new(rm09)).expect("rm09 loads");
            let ds = doors(&level);
            let ps = touchplates(&level, &ds);
            let veh: Vec<_> = ps.iter().filter(|p| p.filter == TouchFilter::Vehicle).collect();
            assert_eq!(veh.len(), 2, "rm09 vehicle touchplates");
        }
        let k02 = "data/map/k02/k02.map";
        if std::path::Path::new(k02).exists() {
            let level = map::read(std::path::Path::new(k02)).expect("k02 loads");
            let ds = doors(&level);
            let ps = touchplates(&level, &ds);
            assert_eq!(ps.len(), 28, "k02 plates load even when some attachment names are absent");
            assert!(ps.iter().all(|p| p.doors.iter().all(|&di| di < ds.len())));
        }
        let rm15 = "data/map/rm15/rm15.map";
        if std::path::Path::new(rm15).exists() {
            let level = map::read(std::path::Path::new(rm15)).expect("rm15 loads");
            let ds = doors(&level);
            let ps = touchplates(&level, &ds);
            assert_eq!(ps.len(), 2);
            assert!(ps.iter().all(|p| !p.doors.is_empty()));
        }
    }
}
