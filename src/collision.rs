//! First-person collision against the level's render triangles.
//!
//! The MAP's per-object collision lists are too sparse to walk on (many rooms
//! have none), so this builds a world from the actual geometry and answers two
//! questions: "what is the floor under this point?" and "push this body out of
//! the walls". Everything here is in MAP space (Y up, Z as stored in the file).
//! Callers that render with `glScalef(1, 1, -1)` must negate Z when converting
//! camera positions to and from MAP space.

use crate::level::{Blast, Level};
use crate::map;

type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
fn add(a: V3, b: V3) -> V3 { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
fn scale(a: V3, s: f32) -> V3 { [a[0] * s, a[1] * s, a[2] * s] }
fn dot(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn len(a: V3) -> f32 { dot(a, a).sqrt() }

/// Tunables for the player body. Units are MAP units (about a centimeter: the
/// stories in rm11 are 400 units apart).
#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub radius: f32,
    /// Feet to top of head
    pub height: f32,
    /// Feet to eye
    pub eye_height: f32,
    /// Feet to top of head and to eye, crouched
    pub crouch_height: f32,
    pub crouch_eye_height: f32,
    /// The original's eye heights, which a man rises and sinks between (`step_eye`)
    pub eye_heights: bool,
    /// Largest ledge that can be walked up without jumping. The original's is 61 (its mover
    /// refuses a floor at or above the old feet plus 61, and its
    /// walls only block where they rise more than 61 over the feet); here the body's lowest
    /// sphere starts this high, which is the same rule for walls, and a floor up to this high
    /// is stepped onto.
    pub step_up: f32,
    /// Largest drop that is walked down (stairs) instead of fallen. The original has no such
    /// limit: any drop falls under gravity, and a short one lands within a few ticks. Ours
    /// snaps a short one so stairs go smoothly.
    pub step_down: f32,
    /// Steepest walkable slope, degrees from horizontal, where the original's slope rule is off
    /// (`CollisionWorld::set_original_slopes`)
    pub max_slope_deg: f32,
    /// Units per second squared: the original's 1960 (the fall speed gathers 1960 each second)
    pub gravity: f32,
    /// Highest ledge the old climb (`CollisionWorld::climb_target`) pulls the body up onto, about
    /// chest height. Only recordings before version 52 play it; later games climb as the
    /// original's rule (`CollisionWorld::ledge_ahead`).
    pub climb_max: f32,
}

/// The original's eye heights over the feet: standing, crouched, and crouched with a move key held
pub(crate) const STAND_EYE: f32 = 150.0;
const CROUCH_EYE: f32 = 75.0;
const CROUCH_MOVE_EYE: f32 = 90.0;
/// How fast the eyes rise and sink between them, in units a second
pub const EYE_SPEED: f32 = 75.0;

impl Default for Params {
    fn default() -> Self {
        Self {
            radius: 30.0,
            height: 180.0,
            eye_height: 165.0,
            crouch_height: 125.0,
            crouch_eye_height: 110.0,
            eye_heights: false,
            step_up: 61.0,
            step_down: 45.0,
            max_slope_deg: 50.0,
            gravity: 1960.0,
            climb_max: 130.0,
        }
    }
}

impl Params {
    /// Feet to top of head, standing or crouched
    pub fn body_height(&self, crouched: bool) -> f32 {
        if crouched { self.crouch_height } else { self.height }
    }

    /// Heights above the feet of the three spheres that stand for a body in clearance checks,
    /// from just over a step to just under the head.
    pub fn sphere_heights(&self, crouched: bool) -> [f32; 3] {
        let (lo, hi) = self.sphere_range(crouched);
        [0, 1, 2].map(|k| lo + (hi - lo) * k as f32 / 2.0)
    }

    /// The lowest and highest of those heights.
    pub fn sphere_range(&self, crouched: bool) -> (f32, f32) {
        let lo = self.step_up + self.radius;
        (lo, (self.body_height(crouched) - self.radius).max(lo))
    }

    /// Feet to eye, standing or crouched
    pub fn eye(&self, crouched: bool) -> f32 {
        if crouched { self.crouch_eye_height } else { self.eye_height }
    }

    /// Feet to eye of a man whose eyes are `drop` under a standing man's now (`step_eye`)
    pub fn eye_of(&self, crouched: bool, drop: f32) -> f32 {
        if self.eye_heights { self.eye_height - drop } else { self.eye(crouched) }
    }

    /// How far a man's eyes are under a standing man's `dt` after they were `drop` under: they sink to the crouched
    /// height as he crouches and rise again as he stands, at one speed, and crouched with a move key held (`moving`) they
    /// are no lower than `CROUCH_MOVE_EYE`
    pub fn step_eye(&self, drop: f32, crouched: bool, moving: bool, dt: f32) -> f32 {
        if !self.eye_heights {
            return 0.0;
        }
        if !crouched {
            return (drop - EYE_SPEED * dt).max(0.0);
        }
        let lowest = if moving { CROUCH_MOVE_EYE } else { self.crouch_eye_height };
        (drop + EYE_SPEED * dt).min(self.eye_height - lowest)
    }
}

/// Player body state. `pos` is the point on the floor between the feet.
#[derive(Clone, Copy, Debug)]
pub struct Player {
    pub pos: V3,
    pub vel_y: f32,
    pub on_ground: bool,
    /// Crouched, which makes the body shorter
    pub crouched: bool,
}

impl Player {
    pub fn new(pos: V3) -> Self {
        Self { pos, vel_y: 0.0, on_ground: false, crouched: false }
    }
}

#[derive(Clone, Debug)]
struct Tri {
    a: V3,
    b: V3,
    c: V3,
    /// Unit normal taken from the MAP's face normal, which defines which side
    /// of the triangle is up.
    n: V3,
    /// Switched off, like a pane of glass that has broken
    off: bool,
    /// A door leaf open far enough that a body goes through it under `CollisionWorld::open_leaves`
    ajar: bool,
    /// Left out because its room is not one that counts around the player right now
    hidden: bool,
    /// The MAP material this face uses (`usize::MAX` for none)
    material: usize,
    /// The room this face belongs to (`NO_ROOM` when its object is not a room's)
    room: u32,
    /// Stops the body from the side: one of the game's walls. Trees, grass and most
    /// furniture are drawn but are no walls (their faces still hold the body up, as the
    /// ground outdoors is in a group with them), and some walls are never drawn.
    wall: bool,
    /// Stops rays (bullets, grenades, sight): a face that is drawn
    ray: bool,
    /// What goes through it besides what its material lets: `BULLETS`, `GRENADES` and `BLASTS`
    /// where its collision groups say so
    passes: u8,
}

impl Tri {
    /// The box it lies in: its least and its most along each axis
    fn lies_in(&self) -> [f32; 6] {
        let lo = |k: usize| self.a[k].min(self.b[k]).min(self.c[k]);
        let hi = |k: usize| self.a[k].max(self.b[k]).max(self.c[k]);
        [lo(0), lo(1), lo(2), hi(0), hi(1), hi(2)]
    }
}

/// Marks faces that are solid whichever rooms are active
const NO_ROOM: u32 = u32::MAX;
/// The least the unit normal of a level's face points up for the game to take the face as a floor
pub const FLOOR_NORMAL_Y: f32 = 0.7754;
/// With `CollisionWorld::original_slopes`: a face that is no floor is a wall where its unit normal
/// points up (or down) by less than this, as the original's level loader sorts a room's faces
pub const WALL_NORMAL_Y: f32 = 0.7954;
/// The least a face of an `ANY_SLOPE_FLOOR` group must point up or down to be a floor at all
pub(crate) const ANY_SLOPE_LEAST_NY: f32 = 0.0001;
const DOOR_FIT_EVERY: f32 = 10.0;
const DOOR_SWEEP_STEPS: usize = 16;
/// What a face is to a blast: a face of the level, one that stops no blast (of an object that can be destroyed, or of
/// a group left out of the rays), or one of an indestructible object, which stops a blast and hides no flash
const LEVEL_FACE: u8 = 0;
const SOFT_FACE: u8 = 1;
const OBJECT_FACE: u8 = 2;
/// How far over a falling man's feet his floor is looked for, and how high over them one refuses the move
pub const FALL_PROBE: f32 = 175.0;
pub const FALL_REFUSE: f32 = 61.0;
/// How close two floors' heights must be to count as the same floor
const SAME_FLOOR: f32 = 0.5;

/// A face a body's cylinder cuts (`CollisionWorld::body_overlap`)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Overlap {
    /// Index into the MAP's materials, if the face has one
    pub material: Option<usize>,
    /// The room whose geometry it is
    pub room: Option<u32>,
    /// The least distance from the body's axis to the face, within the body's height
    pub gap: f32,
    /// The face's room is left out of the solid set in force now (see `set_solid_rooms`): a body
    /// moving now walks through it
    pub culled: bool,
}

/// `body_overlap` leaves out faces this near level (floors, ceilings, steps' treads): a setting of this dev check, no game rule
const OVERLAP_STEEP: f32 = 0.7;

/// The part of triangle `t` between heights `lo` and `hi`, as a polygon (empty if none)
fn clip_to_band(t: [V3; 3], lo: f32, hi: f32) -> Vec<V3> {
    let mut poly: Vec<V3> = t.to_vec();
    for (keep_above, h) in [(true, lo), (false, hi)] {
        let inside = |p: &V3| if keep_above { p[1] >= h } else { p[1] <= h };
        let mut out = Vec::with_capacity(poly.len() + 2);
        for k in 0..poly.len() {
            let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
            if inside(&a) {
                out.push(a);
            }
            if inside(&a) != inside(&b) {
                let f = (h - a[1]) / (b[1] - a[1]);
                out.push(add(a, scale(sub(b, a), f)));
            }
        }
        poly = out;
        if poly.is_empty() {
            break;
        }
    }
    poly
}

/// The least distance on the ground plane (x, z) from `p` to the polygon `poly` seen from above:
/// 0 when `p` lies inside its outline
fn flat_distance_to_polygon(p: V3, poly: &[V3]) -> f32 {
    let seg = |a: V3, b: V3| {
        let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
        let l = dx * dx + dz * dz;
        let f = if l > 0.0 { (((p[0] - a[0]) * dx + (p[2] - a[2]) * dz) / l).clamp(0.0, 1.0) } else { 0.0 };
        ((a[0] + dx * f - p[0]).powi(2) + (a[2] + dz * f - p[2]).powi(2)).sqrt()
    };
    let n = poly.len();
    let mut d = f32::INFINITY;
    let mut crossings = 0;
    for k in 0..n {
        let (a, b) = (poly[k], poly[(k + 1) % n]);
        d = d.min(seg(a, b));
        if (a[2] > p[2]) != (b[2] > p[2]) && p[0] < a[0] + (p[2] - a[2]) / (b[2] - a[2]) * (b[0] - a[0]) {
            crossings += 1;
        }
    }
    if n >= 3 && crossings % 2 == 1 { 0.0 } else { d }
}

/// Where a ray struck the level
#[derive(Clone, Copy, Debug)]
pub struct RayHit {
    pub dist: f32,
    /// Unit normal of the surface, facing back along the ray
    pub normal: V3,
    /// Index into the MAP's materials, if the face has one
    pub material: Option<usize>,
    /// The room whose geometry was hit
    pub room: Option<u32>,
    /// The door whose leaf was hit, as `doors` counts them
    pub door: Option<usize>,
    /// The unbroken pane of glass that was hit, as the level lists them (`glass::panes`)
    pub pane: Option<usize>,
    /// It is an object of the map with a record of its own, not the level itself
    pub object: bool,
    /// The object with a record that was hit, as `Level::map_objects` lists them
    pub thing: Option<usize>,
}

/// One face of an object of the map, for rays
#[derive(Clone, Copy, Debug)]
pub struct ObjectFace {
    pub corners: [V3; 3],
    pub normal: V3,
    /// Index into the level's materials; `usize::MAX` for a face of its box
    pub material: usize,
}

/// An object of the map with a record, as the world holds it: what rays meet and where men are pushed from, whole
/// and broken
#[derive(Clone, Debug)]
pub struct ObjectBody {
    pub room: Option<u32>,
    pub ray: [Vec<ObjectFace>; 2],
    /// Its faces are met from their front only
    pub one_sided: bool,
    /// The corners of the box men are kept out of (bit 0 the far x, bit 1 the far y, bit 2 the far z of the model)
    pub walk: [Option<[V3; 8]>; 2],
    /// Upright faces the walking test alone takes as walls, with their normals: made where it stands whole, and there
    /// until it is destroyed
    pub way: Vec<ObjectFace>,
    /// Whether a blast is stopped by it
    pub shields: [bool; 2],
}

/// Where an object's faces lie among the world's, and how it is now
struct Thing {
    ray: [std::ops::Range<usize>; 2],
    way: std::ops::Range<usize>,
    walk: [Option<[V3; 8]>; 2],
    /// Whole, broken or gone: 0, 1 and `GONE`
    stage: usize,
}

/// The `stage` of an object destroyed
pub const GONE: usize = 2;
/// How far past a man's radius an object's side puts him
const OBJECT_GAP: f32 = 0.5;

/// The outline on the floor's plane of the part of the box with corners `c` between the heights `low` and `high`, as a
/// convex polygon (x, z) wound one way; empty where none of it is between them
fn outline(c: &[V3; 8], low: f32, high: f32) -> Vec<[f32; 2]> {
    let mut points: Vec<[f32; 2]> = c.iter().filter(|p| p[1] >= low && p[1] <= high).map(|p| [p[0], p[2]]).collect();
    let (top, bottom) = c.iter().fold((f32::MIN, f32::MAX), |(t, b), p| (t.max(p[1]), b.min(p[1])));
    if top <= low || bottom >= high {
        return Vec::new();
    }
    for a in 0..8usize {
        for bit in [1, 2, 4] {
            if a & bit != 0 {
                continue;
            }
            let (p, q) = (c[a], c[a | bit]);
            for y in [low, high] {
                if (p[1] - y) * (q[1] - y) < 0.0 {
                    let t = (y - p[1]) / (q[1] - p[1]);
                    points.push([p[0] + (q[0] - p[0]) * t, p[2] + (q[2] - p[2]) * t]);
                }
            }
        }
    }
    // The hull, one side after the other
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let turn = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut hull: Vec<[f32; 2]> = Vec::new();
    for _ in 0..2 {
        let start = hull.len();
        for &p in &points {
            while hull.len() >= start + 2 && turn(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
        points.reverse();
    }
    hull
}

/// Where a circle of `radius` at `at` overlapping the convex polygon `hull` is put clear of it; none where it does not
fn kept_off(hull: &[[f32; 2]], at: [f32; 2], radius: f32) -> Option<[f32; 2]> {
    if hull.len() < 3 {
        return None;
    }
    // The nearest point of the outline, the way out of the side it is on, and whether the middle is inside
    let (mut best, mut inside) = ((f32::INFINITY, [0.0; 2], [0.0; 2]), true);
    for k in 0..hull.len() {
        let (a, b) = (hull[k], hull[(k + 1) % hull.len()]);
        let along = [b[0] - a[0], b[1] - a[1]];
        let long = along[0].hypot(along[1]);
        if long <= 0.0 {
            continue;
        }
        let out = [along[1] / long, -along[0] / long];
        inside &= (at[0] - a[0]) * out[0] + (at[1] - a[1]) * out[1] <= 0.0;
        let t = (((at[0] - a[0]) * along[0] + (at[1] - a[1]) * along[1]) / (long * long)).clamp(0.0, 1.0);
        let q = [a[0] + along[0] * t, a[1] + along[1] * t];
        let d = (at[0] - q[0]).hypot(at[1] - q[1]);
        if d < best.0 {
            best = (d, q, out);
        }
    }
    let (d, q, out) = best;
    if !inside && d >= radius {
        return None;
    }
    let way = if inside || d <= 0.0 { out } else { [(at[0] - q[0]) / d, (at[1] - q[1]) / d] };
    Some([q[0] + way[0] * (radius + OBJECT_GAP), q[1] + way[1] * (radius + OBJECT_GAP)])
}

/// What `CollisionWorld::set_solid_rooms` last did: the rooms it made solid, how many faces there were then, and
/// the faces of each room. A face is hidden or not by its own room's entry alone, so going from one set of rooms
/// to another only the faces of the rooms in either need looking at again.
#[derive(Default)]
struct SolidState {
    rooms: Option<Vec<SolidRoom>>,
    tris: usize,
    by_room: std::collections::HashMap<u32, Vec<u32>>,
    /// The rooms with a face moved since they were last looked at
    moved: Vec<u32>,
    /// What each room that counted only in part came to before: its entries, and which of its faces (in `by_room`'s
    /// order) they hid. The rooms about one man, then another, come to the same few sets over and over, and
    /// finding a part out goes through every face against every hole
    seen: std::collections::HashMap<u32, Vec<(Vec<SolidRoom>, Vec<bool>)>>,
}

/// How many sets of entries a room's hidden faces are kept for (engine: a bound on the memory of them)
const SEEN_SETS: usize = 64;

#[cfg(test)]
thread_local! {
    /// How many faces of rooms counting only in part were worked out on this thread
    static FACES_WORKED_OUT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl SolidState {
    /// A face of `room` moved: the room is looked at again at the next change of the solid ones it is in. Whatever moves a
    /// face has to say so
    fn note_moved(&mut self, room: u32) {
        self.seen.remove(&room);
        if room != NO_ROOM && !self.moved.contains(&room) {
            self.moved.push(room);
        }
    }
}

/// How far to either side of a point a seam or a slit between floors is looked over
pub(crate) const HAIR: f32 = 3.0;

pub struct CollisionWorld {
    /// Upright boxes no one walks into, where they stand now: the vehicles
    pub blockers: Vec<Blocker>,
    tris: Vec<Tri>,
    /// Named groups of triangles that can be switched off: (name, range into `tris`)
    groups: Vec<(String, std::ops::Range<usize>)>,
    glass_tris: std::ops::Range<usize>,
    pane_bounds: Vec<[f32; 6]>,
    pane_cells: std::collections::HashMap<usize, Vec<u32>>,
    // Uniform grid over XZ; each cell lists the triangles overlapping it
    min_x: f32,
    min_z: f32,
    cell: f32,
    cols: usize,
    rows: usize,
    cells: Vec<Vec<u32>>,
    /// The box each face of `tris` lies in, kept beside them so that a ray passes over the many it is nowhere near
    /// without reading them (`nearest_where`). Not used while it is not as long as they are.
    boxes: Vec<[f32; 6]>,
    params: Params,
    /// The doors, each a leaf of triangles that moves as the door opens
    doors: Vec<DoorBody>,
    /// What goes through the faces of each MAP material: `BULLETS` and `GRENADES`, from the
    /// game's texture properties (`gunpass` on a railing, `grenadepass` on a catwalk)
    passes: Vec<u8>,
    /// Rounds, eyes and blasts go through `forgotten` too (`recording::Rules::rail_gaps`); on from the start in a level with any
    pub rail_gaps: bool,
    /// The MAP materials of `cxp::GUNPASS_FORGOTTEN`
    forgotten: Vec<usize>,
    /// Leaves are concealment (`leaf_concealment`): a bullet goes by a leaf card, and a line of sight by its gaps
    pub leaves: bool,
    /// The faces of `tris` that are leaf cards
    leaf_cards: std::collections::HashMap<usize, crate::leaves::LeafCard>,
    /// A leaf that has turned past `LEAF_STOPS_TO`, or slid all the way, stops no body (`Sim::open_leaves`)
    pub open_leaves: bool,
    /// Where the door leaves are in `tris`, all together at the end
    door_tris: std::ops::Range<usize>,
    /// By index into `tris`: the faces of a collision group flagged `ANY_SLOPE_FLOOR` (a face
    /// past its end has no such group)
    any_slope: Vec<bool>,
    /// By index into `tris`: what a face is to a blast (`blast_line`, `flash_line`): `LEVEL_FACE` (a face past its end),
    /// `SOFT_FACE` or `OBJECT_FACE`
    blast_kind: Vec<u8>,
    /// Floors and walls are sorted by the original's slope rule (`set_original_slopes`): a floor is
    /// a face whose normal points up at least `FLOOR_NORMAL_Y`, or any face (not standing on edge)
    /// of an `ANY_SLOPE_FLOOR` group, and a wall is any other face steeper than `WALL_NORMAL_Y`. Off,
    /// a floor is any face no steeper than `Params::max_slope_deg` and a wall any other, as
    /// recordings before the rule were made.
    original_slopes: bool,
    /// The least a face's normal points up to be a floor with the original's slope rule off: that
    /// of `Params::max_slope_deg`
    walkable: f32,
    /// Where each of the level's faces in `tris` comes from: its object and either its group of
    /// drawn faces and its place there, or `NOT_DRAWN` and its collision face (`map::Tag`). The
    /// faces of no object (glass, door leaves) come after these and have none.
    sources: Vec<(u32, u16, u32)>,
    /// The faces (by their place in `tris`) of a room's own object that the level's `.sht` does not
    /// list among the room's floors (`set_listed_floors`)
    unlisted: Vec<bool>,
    /// By index into `tris`: the faces that hold no one up, whatever their slope (a face past its end holds); empty
    /// where the level says every face may
    no_floor: Vec<bool>,
    /// By index into `tris`: the faces of an object that can carry a man over the floor under him (`carried_floor`);
    /// a face past its end cannot
    carried: Vec<bool>,
    /// Whether the faces in `unlisted` are no floors (`set_floor_list`)
    floor_list: bool,
    /// Whether a body on a floor stays on it at its edge (`set_edge_hold`)
    edge_hold: bool,
    /// What `set_solid_rooms` last made solid, and how it knows which faces to look at again
    solid: SolidState,
    /// Whether a face left out of the solid rooms (`hidden`) holds no body up either (`set_floors_follow_rooms`)
    floors_follow_rooms: bool,
    /// Every room's faces count, whatever rooms are asked for (`Level::every_room`)
    every_room: bool,
    /// The objects of the map with records, once they are added (`add_objects`)
    things: Vec<Thing>,
    /// Faces only the walking test takes as walls
    way_only: std::collections::HashSet<usize>,
    /// Faces met from their front only
    one_sided: std::collections::HashSet<usize>,
}

/// How much farther than the nearest face found a face's box must be for the face to be left out of a clearance, units
/// (far more than the rounding of the sums, which at the level's coordinates is a few hundredths)
const CLEARANCE_MARGIN: f32 = 1.0;

#[cfg(test)]
thread_local! {
    /// How many faces a clearance has measured on this thread (for a test of how much work it does)
    pub static CLOSEST_TESTS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Faces bullets go through
const BULLETS: u8 = 1;
/// In `through` of a ray alone, never of a face: the ray is a bullet's path, which goes by a leaf card (`leaves`)
const SHOT: u8 = 8;
/// As `SHOT`: the ray is a line of sight, which goes by a leaf card's gaps and stops at its leaves
const LOOK: u8 = 16;
/// Faces grenades go through
const GRENADES: u8 = 2;
/// Faces a blast reaches through: those bullets pass (rm13's chain fence lets a blast through in
/// the original, though not the grenade), and the leaves of swinging doors (the original blows
/// them apart, wood and metal alike, as the blast goes through; its sliding doors do not break)
const BLASTS: u8 = 4;

/// A door's leaf in the collision world
struct DoorBody {
    door: crate::door::Door,
    /// The leaf's triangles in the door's own space
    local: Vec<[V3; 3]>,
    /// Where they are in `tris`
    range: std::ops::Range<usize>,
    bounds: [f32; 6],
}

/// An upright box in the way of a man walking: a vehicle
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blocker {
    pub at: V3,
    pub yaw: f32,
    pub footprint: crate::vehicle::Footprint,
    /// The bottom and the top of the box over `at`
    pub bottom: f32,
    pub height: f32,
    /// How high the men it stops stand, and how far past a man's radius a side puts him
    pub man_height: f32,
    pub gap: f32,
}

impl Blocker {
    /// Whether a man of `radius` with his feet at `p` is in it
    pub fn holds(&self, p: V3, radius: f32) -> bool {
        let l = crate::vehicle::to_local(self.at, self.yaw, p);
        l[1] < self.height && self.footprint.holds([l[0], l[2]], radius)
    }

    /// How far along the line from `a` to `b` it is met, as a part of the line; none where the line passes it by
    pub fn met(&self, a: V3, b: V3) -> Option<f32> {
        let (from, to) = (crate::vehicle::to_local(self.at, self.yaw, a), crate::vehicle::to_local(self.at, self.yaw, b));
        let f = &self.footprint;
        let (min, max) = ([f.min[0], self.bottom, f.min[1]], [f.max[0], self.height, f.max[1]]);
        let (mut near, mut far) = (0.0f32, 1.0f32);
        for k in 0..3 {
            let d = to[k] - from[k];
            if d == 0.0 {
                if from[k] < min[k] || from[k] > max[k] {
                    return None;
                }
                continue;
            }
            let (x, y) = ((min[k] - from[k]) / d, (max[k] - from[k]) / d);
            (near, far) = (near.max(x.min(y)), far.min(x.max(y)));
        }
        (near <= far).then_some(near)
    }

    /// The corner points on a man's way round it from `from` to `to`, `by` out from it, at the height of `from`; `other`: by
    /// the end that is farther from `to`
    pub fn detour(&self, from: V3, to: V3, other: bool, by: f32) -> Vec<V3> {
        let flat = |p: V3| {
            let l = crate::vehicle::to_local(self.at, self.yaw, p);
            [l[0], l[2]]
        };
        let (a, b) = (flat(from), flat(to));
        let corners = if other { self.footprint.round_other(a, b, by) } else { self.footprint.round(a, b, by) };
        corners.into_iter().map(|c| {
            let w = crate::vehicle::to_world(self.at, self.yaw, [c[0], 0.0, c[1]]);
            [w[0], from[1], w[2]]
        }).collect()
    }
}

/// What a door's leaf moving through a ball does to it (`CollisionWorld::leaf_push`)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeafPush {
    /// Where the ball is put
    pub pos: V3,
    /// The unit direction from the leaf to the ball there
    pub normal: V3,
    /// How far the point of the leaf it is against moved over the whole motion
    pub motion: V3,
}

/// How much nearer than its radius a leaf must come to a ball to push it
const PUSH_SLACK: f32 = 0.5;

/// A door's leaf posed at a fixed pose, and its bounds (`CollisionWorld::pose_leaf`)
#[derive(Clone, Debug)]
pub struct PosedLeaf {
    tris: Vec<Tri>,
    bounds: [f32; 6],
}

#[derive(Clone, Debug)]
pub struct LeafSnapshot {
    bounds: [f32; 6],
    triangles: Option<Vec<Tri>>,
}

impl LeafSnapshot {
    pub fn clear(&self, params: Params, a: V3, b: V3) -> bool {
        let mut lo = 0.0f32;
        let mut hi = 1.0f32;
        for k in 0..3 {
            let (min,max) = if k==1 { (self.bounds[k]-params.height,self.bounds[k+3]) }
                else { (self.bounds[k]-params.radius,self.bounds[k+3]+params.radius) };
            let d = b[k]-a[k];
            if d.abs()<1e-6 { if a[k]<min || a[k]>max { return true; } }
            else { let (x,y)=((min-a[k])/d,(max-a[k])/d); lo=lo.max(x.min(y)); hi=hi.min(x.max(y)); if lo>hi { return true; } }
        }
        let Some(triangles) = &self.triangles else { return false };
        triangles.iter().all(|t| swept_body_distance(&params, a, b, t) >= params.radius - 0.5)
    }
}

fn triangle_bounds<'a>(tris: impl Iterator<Item = &'a Tri>) -> [f32; 6] {
    let mut bounds = [f32::INFINITY, f32::INFINITY, f32::INFINITY,
        f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    for t in tris {
        for at in [t.a, t.b, t.c] {
            for k in 0..3 { bounds[k] = bounds[k].min(at[k]); bounds[k + 3] = bounds[k + 3].max(at[k]); }
        }
    }
    bounds
}

/// The six sides of the box with corners `lo` and `hi`, two triangles each
fn box_faces(lo: V3, hi: V3) -> Vec<[V3; 3]> {
    let corner = |i: usize| [if i & 1 == 0 { lo[0] } else { hi[0] }, if i & 2 == 0 { lo[1] } else { hi[1] }, if i & 4 == 0 { lo[2] } else { hi[2] }];
    let mut out = Vec::new();
    for q in [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]] {
        for (a, b, c) in [(q[0], q[1], q[2]), (q[0], q[2], q[3])] {
            out.push([corner(a), corner(b), corner(c)]);
        }
    }
    out
}

/// Whether a circle of `radius` at `me` meets the flat convex outline round `points`, its inside included
fn footprint_touches(mut points: [[f32; 2]; 8], me: [f32; 2], radius: f32) -> bool {
    points.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let turn = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    // The outline counterclockwise, its lower side and then its upper
    let (mut hull, mut n) = ([[0.0; 2]; 16], 0);
    let mut reversed = points;
    reversed.reverse();
    for side in [points, reversed] {
        let from = n;
        for p in side {
            while n >= from + 2 && turn(hull[n - 2], hull[n - 1], p) <= 0.0 {
                n -= 1;
            }
            hull[n] = p;
            n += 1;
        }
        n -= 1;
    }
    let outline = &hull[..n];
    let edges = || (0..outline.len()).map(|i| (outline[i], outline[(i + 1) % outline.len()]));
    let inside = outline.len() > 2 && edges().all(|(a, b)| turn(a, b, me) >= 0.0);
    inside || edges().any(|(a, b)| {
        let (along, to) = ([b[0] - a[0], b[1] - a[1]], [me[0] - a[0], me[1] - a[1]]);
        let length = along[0] * along[0] + along[1] * along[1];
        let t = if length > 0.0 { ((to[0] * along[0] + to[1] * along[1]) / length).clamp(0.0, 1.0) } else { 0.0 };
        (to[0] - along[0] * t).hypot(to[1] - along[1] * t) < radius
    })
}

/// How far a leaf has turned, in radians, when it stops no body any more (`CollisionWorld::open_leaves`)
const LEAF_STOPS_TO: f32 = 0.523333;

/// One triangle of a door leaf, with the door `open` this far. A leaf with no body for rays (its
/// record's 3D collision type is "none") stops the body but no ray.
fn placed_tri(door: &crate::door::Door, p: [V3; 3], open: f32, material: usize) -> Tri {
    let (a, b, c) = (door.place(p[0], open), door.place(p[1], open), door.place(p[2], open));
    let g = cross(sub(b, a), sub(c, a));
    let l = len(g);
    let n = if l > 1e-6 { scale(g, 1.0 / l) } else { [0.0, 1.0, 0.0] };
    let ray = door.ray_body != crate::door::RayBody::None;
    // A later game's leaf is solid in its posed shape at every angle
    let ajar = door.leaf.track.is_none() && match door.motion {
        crate::door::Motion::Slide { .. } => open >= 1.0,
        crate::door::Motion::Swing { angle } | crate::door::Motion::Spin { amount: angle, .. } => (angle * open).abs() >= LEAF_STOPS_TO,
        crate::door::Motion::Loop { .. } => open.abs() >= LEAF_STOPS_TO,
    };
    Tri { a, b, c, n, off: false, ajar, hidden: false, material, room: NO_ROOM, wall: true, ray, passes: 0 }
}

/// A room that is solid around the player, and how much of it
#[derive(Clone, Debug, PartialEq)]
pub struct SolidRoom {
    pub room: u32,
    /// Planes (a, b, c, d) with a*x + b*y + c*z + d >= 0 on the kept side. When there
    /// are any, only the parts of the room on the kept side of at least one count. A room
    /// next door overlaps the player's, and only what is beyond the portal between them
    /// is really in it.
    pub keep: Vec<[f32; 4]>,
    /// What to leave out of the player's own room where it runs past a portal they are
    /// standing in, into the room beyond. Every cut applies.
    pub cut: Vec<Cut>,
    /// Boxes (min x, y, z, max x, y, z) the room does not count inside: a volume of the
    /// player's room that reaches through this one, like rm11's stairs climbing through the
    /// wall and ceiling of the room below. This room's surfaces there are not really there.
    /// What is within `HOLE_MARGIN` of a portal between the two still counts.
    pub holes: Vec<[f32; 6]>,
}

/// How far beyond the portal to a neighbor a hole starts. A volume reaching through a
/// doorway by a wall's thickness must not take the neighbor's jambs with it.
pub const HOLE_MARGIN: f32 = 50.0;

/// Whether the face `t` is left out of what stops bodies and rays, when `rooms` are the solid ones (None: all of them)
fn hidden_by(t: &Tri, rooms: Option<&[SolidRoom]>) -> bool {
    match rooms {
        None => false,
        Some(rooms) => hidden_in(t, &entries_of(rooms, t.room)),
    }
}

/// The entries of `room` among `rooms`
fn entries_of(rooms: &[SolidRoom], room: u32) -> Vec<&SolidRoom> {
    rooms.iter().filter(|r| r.room == room).collect()
}

/// `hidden_by`, given the entries of the face's room
fn hidden_in(t: &Tri, entries: &[&SolidRoom]) -> bool {
    if t.room == NO_ROOM {
        return false;
    }
    if entries.is_empty() || entries.iter().any(|r| r.keep.is_empty() && r.cut.is_empty() && r.holes.is_empty()) {
        return entries.is_empty();
    }
    let middle = scale(add(add(t.a, t.b), t.c), 1.0 / 3.0);
    let beyond = |p: &[f32; 4]| p[0] * middle[0] + p[1] * middle[1] + p[2] * middle[2] + p[3];
    // A room listed more than once counts wherever any entry has it
    !entries.iter().any(|r| {
        let counts = |c: &Cut| {
            let inside = c.within.is_none_or(|w| middle[0] >= w[0] && middle[0] <= w[2] && middle[2] >= w[1] && middle[2] <= w[3]);
            beyond(&c.plane) >= 0.0 || !inside
        };
        (r.keep.is_empty() || r.keep.iter().any(|p| beyond(p) >= 0.0)) && r.cut.iter().all(counts)
            // A wall's few big triangles reach well outside a hole, so any part in it
            // takes the triangle out
            && !(r.holes.iter().any(|h| reaches_into(t, h)) && r.keep.iter().all(|p| beyond(p) > HOLE_MARGIN))
    })
}

/// Part of a room that does not count: what is on the far side of `plane` (a, b, c, d with
/// a*x + b*y + c*z + d >= 0 where it does count) and inside `within`. Without `within` it
/// is everything on the far side. The limit matters in a big room, such as a courtyard,
/// that has real surfaces beyond a doorway's plane away from the room next door.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    pub plane: [f32; 4],
    /// A floor plan box (min x, min z, max x, max z)
    pub within: Option<[f32; 4]>,
}

impl SolidRoom {
    pub fn whole(room: u32) -> Self {
        Self { room, keep: Vec::new(), cut: Vec::new(), holes: Vec::new() }
    }
}

/// The farthest along an axis a corner of a level may lie, in the engine's units. The grid of the world has a cell for
/// every 200 of them each way, so this bounds what a file can make it take.
pub const FARTHEST: f32 = 200_000.0;

/// An error where a corner of a level is not finite or lies past `FARTHEST`
pub fn check_extent(mut corners: impl Iterator<Item = V3>) -> anyhow::Result<()> {
    match corners.find(|p| !p.iter().all(|v| v.abs() <= FARTHEST)) {
        Some(p) => Err(anyhow::anyhow!("a corner of the level at {p:?} is out of range")),
        None => Ok(()),
    }
}

impl CollisionWorld {
    pub fn from_map(level: &map::Map, params: Params) -> Self {
        Self::from_level(level, params)
    }

    pub fn from_level(level: &dyn Level, params: Params) -> Self {
        let mut tris = Vec::new();
        let mut any_slope = Vec::new();
        let mut blast_kind = Vec::new();
        let mut sources = Vec::new();
        let mut no_floor = Vec::new();
        let glass = level.panes();
        let doors = level.doors();
        let passes = level.materials().iter().map(|m| {
            (if m.passes_shots { BULLETS } else { 0 }) | (if m.passes_grenades { GRENADES } else { 0 }) | (if m.passes_blasts { BLASTS } else { 0 })
        }).collect();
        let forgotten: Vec<usize> = level.materials().iter().enumerate()
            .filter(|(_, m)| crate::cxp::GUNPASS_FORGOTTEN.iter().any(|n| n.eq_ignore_ascii_case(m.picture)))
            .map(|(i, _)| i).collect();
        for f in level.faces() {
            let [a, b, c] = f.corners;
            let passes = (if f.stops_shots { 0 } else { BULLETS }) | (if f.stops_grenades { 0 } else { GRENADES }) | (if f.stops_blasts { 0 } else { BLASTS });
            any_slope.resize(tris.len(), false);
            any_slope.push(f.any_slope_floor);
            if f.rays {
                blast_kind.resize(tris.len(), LEVEL_FACE);
                blast_kind.push(match f.blast {
                    Blast::Level => LEVEL_FACE,
                    Blast::Soft => SOFT_FACE,
                    Blast::Object => OBJECT_FACE,
                });
            }
            if !f.floor {
                no_floor.resize(tris.len(), false);
                no_floor.push(true);
            }
            tris.push(Tri { a, b, c, n: f.normal, off: false, ajar: false, hidden: false, material: f.material.unwrap_or(usize::MAX), room: f.room.unwrap_or(NO_ROOM), wall: f.wall, ray: f.rays, passes });
            sources.push(f.place);
        }

        // Intact glass is solid until it breaks
        let first_glass = tris.len();
        let mut groups = Vec::new();
        for pane in &glass {
            let first = tris.len();
            for t in &pane.tris {
                let (a, b, c) = (t.p[0], t.p[1], t.p[2]);
                let gn = cross(sub(b, a), sub(c, a));
                let gl = len(gn);
                if gl <= 1e-6 { continue; }
                tris.push(Tri { a, b, c, n: scale(gn, 1.0 / gl), off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 });
            }
            groups.push((pane.name.clone(), first..tris.len()));
        }
        let glass_tris = first_glass..tris.len();
        let pane_bounds = groups.iter().map(|(_, range)| triangle_bounds(tris[range.clone()].iter())).collect();

        // Doors start closed, and are solid whichever rooms are around the player
        let mut bodies = Vec::new();
        let first_door = tris.len();
        for door in doors {
            let first = tris.len();
            let leaf = crate::door::leaf_triangles(&door);
            for (p, material) in &leaf {
                tris.push(placed_tri(&door, *p, 0.0, *material));
            }
            let local: Vec<[V3; 3]> = leaf.into_iter().map(|(p, _)| p).collect();
            let bounds = triangle_bounds(tris[first..].iter());
            bodies.push(DoorBody { range: first..tris.len(), local, door, bounds });
        }
        let door_tris = first_door..tris.len();

        let carriers = level.carriers();
        let mut carried: Vec<bool> = sources.iter().map(|&(object, ..)| carriers.contains(&(object as usize))).collect();
        for body in bodies.iter().filter(|body| carriers.contains(&body.door.model_index)) {
            carried.resize(body.range.end, false);
            carried[body.range.clone()].fill(true);
        }

        let (mut min_x, mut min_z) = (f32::INFINITY, f32::INFINITY);
        let (mut max_x, mut max_z) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
        for t in &tris {
            for p in [t.a, t.b, t.c] {
                min_x = min_x.min(p[0]);
                max_x = max_x.max(p[0]);
                min_z = min_z.min(p[2]);
                max_z = max_z.max(p[2]);
            }
        }
        if tris.is_empty() {
            (min_x, min_z, max_x, max_z) = (0.0, 0.0, 1.0, 1.0);
        }

        let cell = 200.0;
        let cols = (((max_x - min_x) / cell).floor() as usize + 1).max(1);
        let rows = (((max_z - min_z) / cell).floor() as usize + 1).max(1);
        let mut world = Self {
            blockers: Vec::new(),
            tris,
            groups,
            glass_tris,
            pane_bounds,
            pane_cells: std::collections::HashMap::new(),
            min_x,
            min_z,
            cell,
            cols,
            rows,
            cells: vec![Vec::new(); cols * rows],
            boxes: Vec::new(),
            params,
            doors: bodies,
            passes,
            door_tris,
            leaves: false,
            leaf_cards: Default::default(),
            open_leaves: false,
            any_slope,
            blast_kind,
            original_slopes: false,
            rail_gaps: !forgotten.is_empty(),
            forgotten,
            walkable: params.max_slope_deg.to_radians().cos(),
            sources,
            no_floor,
            unlisted: Vec::new(),
            floor_list: false,
            edge_hold: false,
            solid: SolidState::default(),
            floors_follow_rooms: false,
            every_room: level.every_room(),
            things: Vec::new(),
            way_only: Default::default(),
            one_sided: Default::default(),
            carried,
        };

        world.boxes = world.tris.iter().map(Tri::lies_in).collect();
        for ti in 0..world.tris.len() {
            let t = &world.tris[ti];
            let xs = [t.a[0], t.b[0], t.c[0]];
            let zs = [t.a[2], t.b[2], t.c[2]];
            let (x0, x1) = (xs.iter().cloned().fold(f32::INFINITY, f32::min), xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max));
            let (z0, z1) = (zs.iter().cloned().fold(f32::INFINITY, f32::min), zs.iter().cloned().fold(f32::NEG_INFINITY, f32::max));
            let (c0, c1) = (world.col(x0), world.col(x1));
            let (r0, r1) = (world.row(z0), world.row(z1));
            for r in r0..=r1 {
                for c in c0..=c1 {
                    world.cells[r * cols + c].push(ti as u32);
                }
            }
        }
        for (i, b) in world.pane_bounds.iter().enumerate() {
            for r in world.row(b[2])..=world.row(b[5]) {
                for c in world.col(b[0])..=world.col(b[3]) {
                    world.pane_cells.entry(r * cols + c).or_default().push(i as u32);
                }
            }
        }
        world
    }

    /// A world that is one level square floor at height `y`, `half` units either way from the
    /// origin: for trying out things that move through the level without a MAP
    pub fn flat_floor(y: f32, half: f32) -> Self {
        let n = [0.0, 1.0, 0.0];
        let corner = |x: f32, z: f32| [x, y, z];
        let tri = |a, b, c| Tri { a, b, c, n, off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 };
        let tris = vec![
            tri(corner(-half, -half), corner(half, -half), corner(half, half)),
            tri(corner(-half, -half), corner(half, half), corner(-half, half)),
        ];
        let cell = 2.0 * half;
        let mut world = Self { blockers: Vec::new(), tris, leaves: false, leaf_cards: Default::default(), open_leaves: false, groups: Vec::new(), glass_tris: 0..0, pane_bounds: Vec::new(), pane_cells: std::collections::HashMap::new(), min_x: -half, min_z: -half, cell, cols: 1, rows: 1, cells: vec![vec![0, 1]], boxes: Vec::new(), params: Params::default(), doors: Vec::new(), passes: Vec::new(), rail_gaps: false, forgotten: Vec::new(), carried: Vec::new(), door_tris: 0..0, any_slope: Vec::new(), blast_kind: Vec::new(), original_slopes: false, walkable: Params::default().max_slope_deg.to_radians().cos(), sources: Vec::new(), no_floor: Vec::new(), unlisted: Vec::new(), floor_list: false, edge_hold: false, solid: SolidState::default(), floors_follow_rooms: false, every_room: false, things: Vec::new(), way_only: Default::default(), one_sided: Default::default() };
        world.cells[0] = vec![0, 1];
        world
    }

    /// The floor `flat_floor` makes with boxes standing on it, each given by two opposite corners;
    /// every face of a box stops bodies and rays: a small world for trying out what walls do
    pub fn floor_with_boxes(y: f32, half: f32, boxes: &[(V3, V3)]) -> Self {
        let in_no_room: Vec<(V3, V3, Option<u32>)> = boxes.iter().map(|&(lo, hi)| (lo, hi, None)).collect();
        Self::floor_with_room_boxes(y, half, &in_no_room)
    }

    /// As `floor_with_boxes`, each box's faces those of a room, when it names one (which
    /// `set_active_rooms` can leave out)
    pub fn floor_with_room_boxes(y: f32, half: f32, boxes: &[(V3, V3, Option<u32>)]) -> Self {
        let mut world = Self::flat_floor(y, half);
        for &(lo, hi, room) in boxes {
            let room = room.unwrap_or(NO_ROOM);
            for [a, b, c] in box_faces(lo, hi) {
                let n = cross(sub(b, a), sub(c, a));
                let n = scale(n, 1.0 / len(n).max(1e-6));
                world.tris.push(Tri { a, b, c, n, off: false, ajar: false, hidden: false, material: usize::MAX, room, wall: true, ray: true, passes: 0 });
            }
        }
        world.cells[0] = (0..world.tris.len() as u32).collect();
        world
    }

    /// As `floor_with_boxes`, and panes of glass, each a flat quad (its corners in turn) with its
    /// name, solid until it is switched off: the panes in the order a level lists them
    pub fn floor_with_panes(y: f32, half: f32, boxes: &[(V3, V3)], panes: &[(&str, [V3; 4])]) -> Self {
        let mut world = Self::floor_with_boxes(y, half, boxes);
        let first = world.tris.len();
        for (name, q) in panes {
            let start = world.tris.len();
            for (a, b, c) in [(q[0], q[1], q[2]), (q[0], q[2], q[3])] {
                let n = cross(sub(b, a), sub(c, a));
                let n = scale(n, 1.0 / len(n).max(1e-6));
                world.tris.push(Tri { a, b, c, n, off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 });
            }
            world.groups.push((name.to_string(), start..world.tris.len()));
            world.pane_bounds.push(triangle_bounds(world.tris[start..].iter()));
        }
        world.glass_tris = first..world.tris.len();
        world.pane_cells.insert(0, (0..panes.len() as u32).collect());
        world.cells[0] = (0..world.tris.len() as u32).collect();
        world
    }

    /// As `floor_with_boxes`, and a shut door (door 0) whose leaf is the box `leaf`, of the
    /// hardest kind to shoot through, and solid to rays
    pub fn floor_with_door(y: f32, half: f32, boxes: &[(V3, V3)], leaf: (V3, V3)) -> Self {
        Self::floor_with_moving_door(y, half, boxes, leaf, crate::door::Motion::Slide { dir: [1.0, 0.0, 0.0], distance: 100.0 })
    }

    /// As `floor_with_door`, the leaf (thin across its local z) opening by `motion` in a second
    pub fn floor_with_moving_door(y: f32, half: f32, boxes: &[(V3, V3)], leaf: (V3, V3), motion: crate::door::Motion) -> Self {
        let mut world = Self::floor_with_boxes(y, half, boxes);
        let mid = [0, 1, 2].map(|k| (leaf.0[k] + leaf.1[k]) / 2.0);
        let door = crate::door::Door {
            name: "door".to_string(), model: "leaf".to_string(), model_index: 0, origin: [0.0; 3],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], motion,
            seconds: 1.0, open_sound: String::new(), close_sound: String::new(), portal: None, rooms: Vec::new(), center_local: mid,
            thin_axis: 2, ray_body: crate::door::RayBody::Box, resistance: crate::door::resistance("SolidThickMetal"), attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
            leaf: Default::default(),
        };
        let first = world.tris.len();
        let local = box_faces(leaf.0, leaf.1);
        for p in &local {
            world.tris.push(placed_tri(&door, *p, 0.0, usize::MAX));
        }
        let bounds = triangle_bounds(world.tris[first..].iter());
        world.doors.push(DoorBody { range: first..world.tris.len(), local, door, bounds });
        world.door_tris = first..world.tris.len();
        world.cells[0] = (0..world.tris.len() as u32).collect();
        world
    }

    pub fn params(&self) -> &Params { &self.params }

    /// `door`'s leaf, the box `lo` to `hi` where it stands shut, as the next door of a test's world
    #[cfg(test)]
    pub(crate) fn add_test_leaf(&mut self, door: crate::door::Door, lo: V3, hi: V3) {
        let first = self.tris.len();
        let local: Vec<[V3; 3]> = box_faces(lo, hi).into_iter().map(|t| t.map(|p| door.unplace(p, 0.0))).collect();
        for p in &local {
            self.tris.push(placed_tri(&door, *p, 0.0, usize::MAX));
        }
        let bounds = triangle_bounds(self.tris[first..].iter());
        let from = self.doors.first().map_or(first, |d| d.range.start);
        self.doors.push(DoorBody { range: first..self.tris.len(), local, door, bounds });
        self.door_tris = from..self.tris.len();
        let added = first as u32..self.tris.len() as u32;
        for cell in &mut self.cells {
            cell.extend(added.clone());
        }
    }

    /// Every face a room's, for a test whose way grid must tell one
    #[cfg(test)]
    pub(crate) fn set_test_room(&mut self, room: u32) {
        for t in &mut self.tris {
            t.room = room;
        }
    }

    /// Door `index`'s leaf as a test says
    #[cfg(test)]
    pub(crate) fn set_test_leaf_of(&mut self, index: usize, leaf: std::sync::Arc<crate::door::Leaf>) {
        self.doors[index].door.leaf = leaf;
    }

    /// Other eye heights, for a test that must hold at more than one
    #[cfg(test)]
    pub fn set_test_eyes(&mut self, standing: f32, crouched: f32) {
        self.params.eye_height = standing;
        self.params.crouch_eye_height = crouched;
    }

    /// Feeds `put` what a body's walk over the level is a function of, for a cache's key: the
    /// body's params; every face but the door leaves (corners, normal, room, material, whether
    /// it is a wall, what passes through it, whether it is switched off, as a broken pane is);
    /// what passes each material; and each door's leaf in its own space, placed shut and fully
    /// open, with which of its faces are switched off. Not how the doors stand now, nor what
    /// only rays or the drawing read.
    pub fn digest(&self, put: &mut dyn FnMut(&[u8])) {
        put(format!("{:?}", self.params).as_bytes());
        let face = |put: &mut dyn FnMut(&[u8]), t: &Tri| {
            for v in t.a.iter().chain(&t.b).chain(&t.c).chain(&t.n) {
                put(&v.to_bits().to_le_bytes());
            }
            put(&t.room.to_le_bytes());
            put(&(t.material as u64).to_le_bytes());
            put(&[t.off as u8, t.wall as u8, t.passes]);
        };
        put(&(self.tris.len() as u64).to_le_bytes());
        for (i, t) in self.tris.iter().enumerate() {
            if !self.door_tris.contains(&i) {
                face(put, t);
            }
        }
        put(&self.all_passes());
        // Only with the rule on, so a key made before it stays the same
        if self.original_slopes {
            put(b"original slopes");
            put(&self.any_slope.iter().map(|&b| b as u8).collect::<Vec<u8>>());
        }
        // Only for a level that says some face holds no one, for the same reason
        if !self.no_floor.is_empty() {
            put(b"no floors");
            put(&self.no_floor.iter().map(|&b| b as u8).collect::<Vec<u8>>());
        }
        // Which faces are no floors, only while the list counts, so that a world without it keys
        // the same as before
        if self.floor_list {
            put(b"listed floors");
            for (i, &u) in self.unlisted.iter().enumerate() {
                if u {
                    put(&(i as u64).to_le_bytes());
                }
            }
        }
        put(&(self.doors.len() as u64).to_le_bytes());
        for d in &self.doors {
            put(&(d.local.len() as u64).to_le_bytes());
            for (p, i) in d.local.iter().zip(d.range.clone()) {
                for open in [0.0, 1.0] {
                    for v in p.iter().flat_map(|&c| d.door.place(c, open)) {
                        put(&v.to_bits().to_le_bytes());
                    }
                }
                put(&[self.tris[i].off as u8]);
            }
        }
    }

    /// One number for all a walk over the level goes by as it stands now (`digest`, with the leaves where they are and the
    /// rules for floors and leaves): the same number, the same walk grid
    pub fn walk_mark(&self) -> u64 {
        use std::hash::Hasher;
        let mut mark = std::collections::hash_map::DefaultHasher::new();
        self.digest(&mut |b| mark.write(b));
        for t in &self.tris[self.door_tris.clone()] {
            t.a.iter().chain(&t.b).chain(&t.c).for_each(|v| mark.write_u32(v.to_bits()));
            // (an ajar leaf is no wall under `open_leaves`, which says nothing of a shut one)
            mark.write(&[(t.ajar && self.open_leaves) as u8]);
        }
        mark.write(&[self.edge_hold as u8, self.floors_follow_rooms as u8]);
        mark.write_u32(self.walkable.to_bits());
        mark.finish()
    }

    /// Feeds `put` everything the world holds as it stands, for the key of a walk grid kept on
    /// disk (`sim::nav::store`): more than a walk reads, so that nothing it reads is left out.
    /// Every field is named here, so that a new one has to be placed.
    pub fn grid_digest(&self, put: &mut dyn FnMut(&[u8])) {
        let CollisionWorld { blockers, tris, groups, glass_tris, pane_bounds, pane_cells, min_x, min_z, cell, cols, rows, cells,
            params, doors, passes: _, open_leaves, door_tris, any_slope, blast_kind, original_slopes, walkable, sources, unlisted,
            no_floor, floor_list, edge_hold,
            // What `set_solid_rooms` was last asked: what it did is each face's `hidden`
            solid: _,
            floors_follow_rooms, every_room, things, way_only, one_sided,
            // (in `all_passes`)
            rail_gaps: _, forgotten: _,
            // (leaves stop bodies either way, so they are nothing to a walk)
            leaves: _, leaf_cards: _,
            // (told from the faces)
            boxes: _, carried: _ } = self;
        let text = format!("{:?}", (blockers, groups, glass_tris, pane_bounds, (min_x, min_z, cell, cols, rows), params, door_tris,
            (open_leaves, original_slopes, walkable, floor_list, edge_hold, floors_follow_rooms)));
        put(text.as_bytes());
        // Said only where it holds, so that a walk grid kept of any other level is still its
        if *every_room {
            put(b"every room");
        }
        let mut word = |v: u64| put(&v.to_le_bytes());
        word(tris.len() as u64);
        for t in tris {
            let Tri { a, b, c, n, off, ajar, hidden, material, room, wall, ray, passes } = t;
            for v in a.iter().chain(b).chain(c).chain(n) {
                word(u64::from(v.to_bits()));
            }
            word(*material as u64);
            word(u64::from(*room));
            word(u64::from(*off) | u64::from(*ajar) << 1 | u64::from(*hidden) << 2 | u64::from(*wall) << 3 | u64::from(*ray) << 4 | u64::from(*passes) << 8);
        }
        let sorted = |set: &std::collections::HashSet<usize>| {
            let mut v: Vec<usize> = set.iter().copied().collect();
            v.sort_unstable();
            v
        };
        let mut panes: Vec<(&usize, &Vec<u32>)> = pane_cells.iter().collect();
        panes.sort_unstable();
        // The lists by face only up to the last entry that says something: past its end a list says nothing, and how long
        // it is goes by when it was made
        fn said<T: PartialEq>(list: &[T], nothing: T) -> &[T] {
            &list[..list.iter().rposition(|v| *v != nothing).map_or(0, |i| i + 1)]
        }
        let by_face = (said(any_slope, false), said(blast_kind, LEVEL_FACE), said(unlisted, false), said(no_floor, false));
        let text = format!("{:?}", (panes, self.all_passes(), by_face, sources, sorted(way_only), sorted(one_sided)));
        put(text.as_bytes());
        for list in cells {
            put(&(list.len() as u64).to_le_bytes());
            list.iter().for_each(|i| put(&i.to_le_bytes()));
        }
        for DoorBody { door, local, range, bounds } in doors {
            put(format!("{:?}", (door, local, range, bounds)).as_bytes());
        }
        for Thing { ray, way, walk, stage } in things {
            put(format!("{:?}", (ray, way, walk, stage)).as_bytes());
        }
    }

    /// Everything built of a level, as text, to hold one build's against another's
    #[cfg(test)]
    pub(crate) fn canon(&self) -> String {
        let doors: Vec<String> = self.doors.iter().map(|b| {
            let DoorBody { door: d, local: own_space, range, bounds } = b;
            format!("{:?}", (range, own_space, bounds, (&d.name, &d.model, d.model_index, d.origin, d.axes, d.motion, d.seconds), (&d.open_sound, &d.close_sound, d.portal, &d.rooms, d.center_local, d.thin_axis),
                (d.ray_body, d.resistance, &d.attachments, d.start_locked, d.auto, d.anim, &d.loop_sound)))
        }).collect();
        let mut pane_cells: Vec<_> = self.pane_cells.iter().collect();
        pane_cells.sort();
        format!("{:?}{:?}", &self.unlisted, ((&self.tris, &self.any_slope, &self.blast_kind, &self.sources, &self.passes, doors, &self.groups), (&self.glass_tris, &self.door_tris, &self.pane_bounds, pane_cells, &self.cells, (self.min_x, self.min_z, self.cols, self.rows))))
    }

    /// Which faces are leaf cards, by where the level lists each (`SolidFace::place`)
    pub fn set_leaf_cards(&mut self, mut cards: std::collections::HashMap<(u32, u16, u32), crate::leaves::LeafCard>) {
        self.leaf_cards = self.sources.iter().enumerate().filter_map(|(i, place)| cards.remove(place).map(|c| (i, c))).collect();
    }

    /// How many faces are leaf cards
    pub fn leaf_card_count(&self) -> usize {
        self.leaf_cards.len()
    }

    /// The doors, in the order `set_door_open` takes them
    pub fn doors(&self) -> impl Iterator<Item = &crate::door::Door> {
        self.doors.iter().map(|d| &d.door)
    }

    /// The door whose leaf a bullet struck at `point`, on the side `normal` faces, as the doors
    /// stand now: its number as `doors` counts
    pub fn door_struck(&self, point: V3, normal: V3) -> Option<usize> {
        const BACK: f32 = 2.0;
        let from = [point[0] + normal[0] * BACK, point[1] + normal[1] * BACK, point[2] + normal[2] * BACK];
        let dir = [-normal[0], -normal[1], -normal[2]];
        self.doors.iter().position(|b| {
            self.tris[b.range.clone()].iter().filter(|t| !t.off).any(|t| crate::combat::ray_triangle(from, dir, t.a, t.b, t.c).is_some_and(|d| (d - BACK).abs() <= 0.75))
        })
    }

    /// How far, across the floor, door `index`'s leaf is from a man at `at` standing `tall`: its
    /// faces as it stands, or with `sweep` (how open it is and where it is heading) all it will
    /// cross
    pub(crate) fn leaf_gap(&self, index: usize, at: V3, tall: f32, sweep: Option<(f32, f32)>) -> f32 {
        let over = |lo: f32, hi: f32| at[1] + tall >= lo && at[1] <= hi;
        let Some(door) = self.doors.get(index) else { return f32::INFINITY };
        if let Some(b) = sweep.and_then(|(open, target)| self.door_sweep(index, open, target)) {
            let out = |v: f32, lo: f32, hi: f32| (lo - v).max(v - hi).max(0.0);
            return if over(b[1], b[4]) { out(at[0], b[0], b[3]).hypot(out(at[2], b[2], b[5])) } else { f32::INFINITY };
        }
        let edge = |a: V3, b: V3| {
            let (x, z) = (b[0] - a[0], b[2] - a[2]);
            let along = if x == 0.0 && z == 0.0 { 0.0 } else { (((at[0] - a[0]) * x + (at[2] - a[2]) * z) / (x * x + z * z)).clamp(0.0, 1.0) };
            (at[0] - a[0] - x * along).hypot(at[2] - a[2] - z * along)
        };
        self.tris[door.range.clone()].iter()
            .filter(|t| over(t.a[1].min(t.b[1]).min(t.c[1]), t.a[1].max(t.b[1]).max(t.c[1])))
            .map(|t| edge(t.a, t.b).min(edge(t.b, t.c)).min(edge(t.c, t.a)))
            .fold(f32::INFINITY, f32::min)
    }

    /// Body clearance from one door leaf, independent of the active room set.
    pub fn door_clearance(&self, p: &Player, index: usize) -> f32 {
        let Some(door) = self.doors.get(index) else { return f32::INFINITY };
        let bounds = door.bounds;
        if p.pos[0] + self.params.radius < bounds[0] || p.pos[0] - self.params.radius > bounds[3]
            || p.pos[2] + self.params.radius < bounds[2] || p.pos[2] - self.params.radius > bounds[5]
            || p.pos[1] + self.params.body_height(p.crouched) < bounds[1] || p.pos[1] > bounds[4] {
            return f32::INFINITY;
        }
        door.range.clone().filter(|&i| !self.tris[i].off)
            .map(|i| body_distance(&self.params, p.pos, p.crouched, &self.tris[i]) - self.params.radius)
            .fold(f32::INFINITY, f32::min)
    }

    /// Whether the closed leaf obstructs a standing body's next walking leg.
    pub fn closed_door_blocks(&self, from: V3, to: V3, index: usize) -> bool {
        let Some(tris) = self.leaf_posed(index, 0.0) else { return false };
        self.leaf_on_leg(&tris, from, to)
    }

    /// Whether door `index`'s leaf, posed `open` (0 closed to 1 open) whatever it stands at now,
    /// is on the leg of a standing body walking from `from` to `to`: as `door_path_clear` judges
    /// the leaf as it stands, the leg's bounds first
    pub fn leaf_blocks(&self, from: V3, to: V3, index: usize, open: f32) -> bool {
        self.pose_leaf(index, open).is_some_and(|leaf| self.posed_leaf_blocks(&leaf, from, to))
    }

    /// Door `index`'s leaf posed `open` (0 closed to 1 open) whatever it stands at now, with its
    /// bounds: to test many legs against one pose (`posed_leaf_blocks`)
    pub fn pose_leaf(&self, index: usize, open: f32) -> Option<PosedLeaf> {
        let tris = self.leaf_posed(index, open)?;
        let bounds = triangle_bounds(tris.iter());
        Some(PosedLeaf { tris, bounds })
    }

    /// Whether `leaf` is on the leg of a standing body walking from `from` to `to`, as
    /// `leaf_blocks` judges it: the leg's bounds first
    pub fn posed_leaf_blocks(&self, leaf: &PosedLeaf, from: V3, to: V3) -> bool {
        let b = leaf.bounds;
        let radius = self.params.radius;
        if from[0].max(to[0]) + radius < b[0] || from[0].min(to[0]) - radius > b[3]
            || from[2].max(to[2]) + radius < b[2] || from[2].min(to[2]) - radius > b[5]
            || from[1].max(to[1]) + self.params.height < b[1] || from[1].min(to[1]) > b[4] { return false; }
        self.leaf_on_leg(&leaf.tris, from, to)
    }

    /// Door `index`'s unbroken leaf faces, posed `open`
    fn leaf_posed(&self, index: usize, open: f32) -> Option<Vec<Tri>> {
        let door = self.doors.get(index)?;
        Some(door.local.iter().zip(door.range.clone()).filter(|(_, i)| !self.tris[*i].off)
            .map(|(&p, _)| placed_tri(&door.door, p, open, usize::MAX)).collect())
    }

    /// Whether a standing body walking from `from` to `to` comes nearer `tris` than its radius
    fn leaf_on_leg(&self, tris: &[Tri], from: V3, to: V3) -> bool {
        let steps = (len(sub(to, from)) / DOOR_FIT_EVERY).ceil().max(1.0) as usize;
        (0..=steps).any(|i| {
            let feet = [0, 1, 2].map(|k| from[k] + (to[k] - from[k]) * i as f32 / steps as f32);
            tris.iter().any(|t| body_distance(&self.params, feet, false, t) < self.params.radius - 0.5)
        })
    }

    pub fn door_path_clear(&self, from: V3, to: V3, index: usize) -> bool {
        let Some(door) = self.doors.get(index) else { return true };
        let b = door.bounds;
        let radius = self.params.radius;
        if from[0].max(to[0]) + radius < b[0] || from[0].min(to[0]) - radius > b[3]
            || from[2].max(to[2]) + radius < b[2] || from[2].min(to[2]) - radius > b[5]
            || from[1].max(to[1]) + self.params.height < b[1] || from[1].min(to[1]) > b[4] { return true; }
        let steps = (len(sub(to, from)) / DOOR_FIT_EVERY).ceil().max(1.0) as usize;
        (0..=steps).all(|i| {
            let feet = [0, 1, 2].map(|k| from[k] + (to[k] - from[k]) * i as f32 / steps as f32);
            self.door_clearance(&Player::new(feet), index) >= -0.5
        })
    }

    /// Conservative bounds for an observed leaf over its remaining motion. Circular
    /// arcs stay within their endpoint chord plus its sagitta, including between poses.
    fn door_sweep(&self, index: usize, open: f32, target: f32) -> Option<[f32; 6]> {
        let body = self.doors.get(index)?;
        let mut bounds = body.bounds;
        for p in body.local.iter().flatten() {
            let end = body.door.place(*p, target);
            for k in 0..3 { bounds[k] = bounds[k].min(end[k]); bounds[k + 3] = bounds[k + 3].max(end[k]); }
        }
        let turning = match body.door.motion {
            crate::door::Motion::Swing { angle } => Some(angle),
            crate::door::Motion::Spin { amount, .. } => Some(amount),
            // Round and round: any part of a turn may be gone through
            crate::door::Motion::Loop { .. } => Some(std::f32::consts::TAU / (target - open).abs().max(f32::EPSILON)),
            crate::door::Motion::Slide { .. } => None,
        };
        if open != target && let Some(angle) = turning {
            let radius = body.local.iter().flatten().map(|p| len(*p)).fold(0.0, f32::max);
            let turn = (angle*(target-open)).abs().min(std::f32::consts::TAU);
            let margin = radius*(1.0-(turn*0.5).cos());
            for k in 0..3 { bounds[k] -= margin; bounds[k+3] += margin; }
        }
        Some(bounds)
    }

    pub fn freeze_leaf(&self, index: usize, open: f32, target: f32) -> Option<LeafSnapshot> {
        Some(LeafSnapshot { bounds: self.door_sweep(index,open,target)?,
            triangles: (open==target).then(|| self.tris[self.doors[index].range.clone()].iter().filter(|t| !t.off).cloned().collect()) })
    }

    /// How far `at` is from door `index`'s unbroken leaf as it stands now
    pub fn leaf_distance(&self, index: usize, at: V3) -> f32 {
        let Some(body) = self.doors.get(index) else { return f32::INFINITY };
        body.range.clone().filter(|&i| !self.tris[i].off).map(|i| len(sub(at, closest_on_triangle(at, &self.tris[i])))).fold(f32::INFINITY, f32::min)
    }

    /// Whether door `index`'s leaf could touch a man at `feet` anywhere on its way
    pub fn leaf_within_reach(&self, index: usize, feet: V3, radius: f32) -> bool {
        let Some(body) = self.doors.get(index) else { return false };
        let Some(track) = &body.door.leaf.track else { return true };
        let hinge = body.door.place([0.0; 3], 0.0);
        // The farthest any of the leaf stands from its hinge, and the farthest the hinge itself goes
        let long = body.local.iter().flatten().map(|&p| len(p)).fold(0.0, f32::max);
        let goes = track.places.iter().map(|&(_, at)| len(sub(at, hinge))).fold(0.0, f32::max);
        (feet[0] - hinge[0]).hypot(feet[2] - hinge[2]) <= long + goes + radius
    }

    /// Into how many parts a later game's leaf's way from `from` to `to` open is cut so that no part of it moves
    /// farther than `width`
    pub fn leaf_parts(&self, index: usize, from: f32, to: f32, width: f32) -> u32 {
        let Some(body) = self.doors.get(index) else { return 1 };
        let Some(track) = &body.door.leaf.track else { return 1 };
        let long = body.local.iter().flatten().map(|&p| len(p)).fold(0.0, f32::max);
        // The fastest the clip moves the farthest point of the leaf, per the whole of its way
        let turned = |a: &[f32; 4], b: &[f32; 4]| 2.0 * a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>().abs().min(1.0).acos();
        let turning = track.turns.windows(2).map(|k| long * turned(&k[0].1, &k[1].1) / (k[1].0 - k[0].0).max(f32::EPSILON)).fold(0.0, f32::max);
        let going = track.places.windows(2).map(|k| len(sub(k[1].1, k[0].1)) / (k[1].0 - k[0].0).max(f32::EPSILON)).fold(0.0, f32::max);
        ((turning + going) * (to - from).abs() / width).ceil() as u32
    }

    /// Whether a man standing at `feet` (a vertical cylinder of `radius` and `height` above his feet)
    /// touches door `index`'s leaf, the box of all its vertices, as it stands at `open`: the 2D test
    /// as the door's own update does. Not at all above or below it (touching counts); then each
    /// edge, along each of the box's axes that has a flat extent, is tried: his centre must be on
    /// the edge's outer side, or on its line, within `radius` of it, and its foot on the line must
    /// lie within the edge, or within half a radius beyond either end and within `radius` of that
    /// end. A centre inside the box's flat outline touches no edge from outside and does not count.
    pub fn leaf_touches_cylinder(&self, index: usize, open: f32, feet: V3, radius: f32, height: f32) -> bool {
        let Some(body) = self.doors.get(index) else { return false };
        if !self.leaf_within_reach(index, feet, radius) {
            return false;
        }
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in body.local.iter().flatten() {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        if lo[0] > hi[0] {
            return false;
        }
        // The eight corners, by which of the box's axes are at their top
        let corner = |bits: usize| body.door.place([0, 1, 2].map(|k| if bits >> k & 1 == 1 { hi[k] } else { lo[k] }), open);
        let corners: [V3; 8] = std::array::from_fn(corner);
        let (low, high) = corners.iter().fold((f32::MAX, f32::MIN), |(l, h), c| (l.min(c[1]), h.max(c[1])));
        if high < feet[1] || feet[1] + height < low {
            return false;
        }
        let middle = [0, 1, 2].map(|k| corners.iter().map(|c| c[k]).sum::<f32>() / 8.0);
        let me = [feet[0], feet[2]];
        // A later game's leaf is touched by a man within its posed footprint too
        if body.door.leaf.track.is_some() {
            return footprint_touches(corners.map(|c| [c[0], c[2]]), me, radius);
        }
        for axis in 0..3 {
            let (a, b) = (corners[7], corners[7 ^ (1 << axis)]);
            let along = [a[0] - b[0], a[2] - b[2]];
            if along[0].abs() < FLAT_EXTENT && along[1].abs() < FLAT_EXTENT {
                continue;
            }
            let length = (along[0] * along[0] + along[1] * along[1]).sqrt();
            let normal = [-along[1] / length, along[0] / length];
            // The four edges along this axis, by the other two axes' corners
            let others: Vec<usize> = (0..3).filter(|&k| k != axis).collect();
            for (n, pick) in [(0, 0), (1, 1), (2, 2), (3, 3)] {
                let bits = (pick & 1) << others[0] | (pick >> 1 & 1) << others[1];
                let (start, end) = (corners[bits], corners[bits | 1 << axis]);
                let (a2, b2) = ([start[0], start[2]], [end[0], end[2]]);
                // Pointing away from the box's middle (a centre on the line flips for the last two edges)
                let away = normal[0] * (middle[0] - a2[0]) + normal[1] * (middle[2] - a2[1]);
                let flip = if n < 2 { away > 0.0 } else { away >= 0.0 };
                let nrm = if flip { [-normal[0], -normal[1]] } else { normal };
                let s = (me[0] - a2[0]) * nrm[0] + (me[1] - a2[1]) * nrm[1];
                if !(s > -radius && s < radius && s >= 0.0) {
                    continue;
                }
                let foot = [me[0] - s * nrm[0], me[1] - s * nrm[1]];
                let c = if nrm[0].abs() > nrm[1].abs() { 1 } else { 0 };
                let (lo_end, hi_end) = if a2[c] <= b2[c] { (a2, b2) } else { (b2, a2) };
                let t = foot[c];
                let near = |end: [f32; 2]| (me[0] - end[0]).powi(2) + (me[1] - end[1]).powi(2) <= radius * radius;
                if (t >= lo_end[c] && t < hi_end[c])
                    || (t >= lo_end[c] - radius / 2.0 && t < lo_end[c] && near(lo_end))
                    || (t > hi_end[c] && t <= hi_end[c] + radius / 2.0 && near(hi_end))
                {
                    return true;
                }
            }
        }
        false
    }

    /// What door `index`'s leaf, moving from `from` to `to` open (0 shut to 1 open), does to a ball
    /// of `radius` at `centre` (a grenade): None if it never comes nearer it than its radius on the
    /// way. Otherwise, from the step before they met the ball goes on with the leaf as if stuck to
    /// it, as far as the level and the other doors' leaves let it; where they stop it short (a
    /// grenade under a door coming down onto the floor), it is squeezed out of the leaf's way across
    /// the leaf's face, to the side it is on. The leaf is moved in steps of half the radius at most,
    /// so it cannot pass over the ball between two of them; only a leaf coming nearer pushes, not
    /// one moving past the ball along its face.
    pub fn leaf_push(&self, index: usize, from: f32, to: f32, centre: V3, radius: f32) -> Option<LeafPush> {
        let body = self.doors.get(index)?;
        if from == to {
            return None;
        }
        // Where the leaf goes, round the ball
        let b = self.door_sweep(index, to, from)?;
        if (0..3).any(|k| centre[k] < b[k] - radius || centre[k] > b[k + 3] + radius) {
            return None;
        }
        let door = &body.door;
        let live: Vec<[V3; 3]> = body.local.iter().zip(body.range.clone()).filter(|(_, i)| !self.tris[*i].off).map(|(p, _)| *p).collect();
        let nearest = |open: f32, at: V3| live.iter().map(|&p| {
            let t = placed_tri(door, p, open, usize::MAX);
            let q = closest_on_triangle(at, &t);
            (len(sub(at, q)), q)
        }).min_by(|a, b| a.0.total_cmp(&b.0));
        let travel = live.iter().flatten().map(|&p| len(sub(door.place(p, to), door.place(p, from)))).fold(0.0, f32::max);
        let steps = ((travel / (radius * 0.5)).ceil() as usize).clamp(1, 256);
        let open_at = |k: usize| from + (to - from) * k as f32 / steps as f32;
        let mut before = nearest(from, centre)?.0;
        let mut met = None;
        for k in 1..=steps {
            let d = nearest(open_at(k), centre)?.0;
            if d < radius - PUSH_SLACK && d < before - 1e-3 {
                met = Some(k);
                break;
            }
            before = d;
        }
        let met = met?;
        let stuck = door.unplace(centre, open_at(met - 1));
        let carried = door.place(stuck, to);
        let motion = sub(carried, door.place(stuck, from));
        // What else stops a grenade: everything but this leaf
        let others = |i: usize, t: &Tri| !body.range.contains(&i) && self.stops_rays(t);
        let reach = |at: V3, way: V3| -> V3 {
            let far = len(way);
            if far < 1e-4 {
                return at;
            }
            let dir = scale(way, 1.0 / far);
            match self.nearest_where(at, dir, far + radius, GRENADES, others) {
                Some((d, _)) if d - radius < far => add(at, scale(dir, (d - radius).max(0.0))),
                _ => add(at, way),
            }
        };
        let mut pos = reach(centre, sub(carried, centre));
        let (d, q) = nearest(to, pos)?;
        if d < radius - PUSH_SLACK {
            if len(sub(pos, carried)) > 1e-3 {
                // Held short of where the leaf took it: out across the leaf's face, to its side
                let axis = match door.motion {
                    crate::door::Motion::Slide { .. } | crate::door::Motion::Spin { .. } | crate::door::Motion::Loop { .. } => door.thin_axis,
                    crate::door::Motion::Swing { .. } => 1 - door.hinge(),
                };
                let mut unit = [0.0; 3];
                unit[axis] = 1.0;
                let face = sub(door.place(unit, to), door.place([0.0; 3], to));
                let face = scale(face, 1.0 / len(face).max(1e-6));
                let side = if dot(sub(pos, door.center(to)), face) >= 0.0 { face } else { scale(face, -1.0) };
                let out = live.iter().flatten().map(|&p| dot(sub(door.place(p, to), pos), side)).fold(0.0, f32::max) + radius;
                pos = reach(pos, scale(side, out));
            } else if d > 1e-4 {
                pos = add(q, scale(sub(pos, q), radius / d));
            }
        }
        let (d, q) = nearest(to, pos)?;
        let normal = if d > 1e-4 { scale(sub(pos, q), 1.0 / d) } else if len(motion) > 1e-4 { scale(motion, 1.0 / len(motion)) } else { [0.0, 1.0, 0.0] };
        Some(LeafPush { pos, normal, motion })
    }

    /// Panes touched by a standing body anywhere along this leg, even if already broken.
    pub fn panes_on_leg(&self, from: V3, to: V3) -> Vec<u32> {
        if self.pane_cells.is_empty() { return Vec::new(); }
        if self.pane_bounds.len() <= 8 {
            return (0..self.pane_bounds.len() as u32).filter(|&p| self.pane_touches_leg(from, to, p)).collect();
        }
        let radius = self.params.radius;
        let mut candidates = Vec::new();
        for r in self.row(from[2].min(to[2]) - radius)..=self.row(from[2].max(to[2]) + radius) {
            for c in self.col(from[0].min(to[0]) - radius)..=self.col(from[0].max(to[0]) + radius) {
                if let Some(panes) = self.pane_cells.get(&(r * self.cols + c)) {
                    for &pane in panes {
                        if !candidates.contains(&pane) { candidates.push(pane); }
                    }
                }
            }
        }
        candidates.retain(|&pane| self.pane_touches_leg(from, to, pane));
        candidates.sort_unstable();
        candidates
    }

    fn pane_touches_leg(&self, from: V3, to: V3, pane: u32) -> bool {
        let radius = self.params.radius;
        let b = self.pane_bounds[pane as usize];
        if from[0].max(to[0]) + radius < b[0] || from[0].min(to[0]) - radius > b[3]
            || from[2].max(to[2]) + radius < b[2] || from[2].min(to[2]) - radius > b[5]
            || from[1].max(to[1]) + self.params.height < b[1] || from[1].min(to[1]) > b[4] { return false; }
        self.groups[pane as usize].1.clone().any(|i| swept_body_distance(&self.params, from, to, &self.tris[i]) < radius - 0.5)
    }

    pub fn pane_broken(&self, index: u32) -> bool {
        self.groups.get(index as usize).is_some_and(|(_, range)| range.clone().all(|i| self.tris[i].off))
    }

    pub fn pane_path_clear(&self, from: V3, to: V3) -> bool {
        if self.pane_cells.is_empty() { return true; }
        let radius = self.params.radius;
        let (c0, c1) = (self.col(from[0].min(to[0]) - radius), self.col(from[0].max(to[0]) + radius));
        let (r0, r1) = (self.row(from[2].min(to[2]) - radius), self.row(from[2].max(to[2]) + radius));
        let clear = |p| self.pane_broken(p) || !self.pane_touches_leg(from, to, p);
        // A long leg can cover many empty cells. Scan the pane bounds when that is cheaper.
        if self.pane_bounds.len() <= 8 || (c1 - c0 + 1) * (r1 - r0 + 1) >= self.pane_bounds.len() {
            return (0..self.pane_bounds.len() as u32).all(clear);
        }
        for r in r0..=r1 {
            for c in c0..=c1 {
                if self.pane_cells.get(&(r * self.cols + c)).is_some_and(|panes| panes.iter().any(|&p| !clear(p))) {
                    return false;
                }
            }
        }
        true
    }

    /// Whether a stationary body stays clear as this leaf opens through its whole travel.
    pub fn door_sweep_clear(&self, p: &Player, index: usize) -> bool {
        let Some(door) = self.doors.get(index) else { return true };
        (0..=DOOR_SWEEP_STEPS).all(|step| door.local.iter().zip(door.range.clone()).filter(|(_, i)| !self.tris[*i].off).all(|(&local, _)| {
            let t = placed_tri(&door.door, local, step as f32 / DOOR_SWEEP_STEPS as f32, usize::MAX);
            body_distance(&self.params, p.pos, p.crouched, &t) >= self.params.radius - 0.5
        }))
    }

    /// Whether a man can walk straight from `from` to `to` once door `index` stands open
    pub fn open_door_path_clear(&self, from: V3, to: V3, index: usize) -> bool {
        let Some(door) = self.doors.get(index) else { return true };
        let leaf: Vec<Tri> = door.local.iter().zip(door.range.clone()).filter(|(_, i)| !self.tris[*i].off)
            .map(|(&local, _)| placed_tri(&door.door, local, 1.0, usize::MAX)).collect();
        let steps = (len(sub(to, from)) / DOOR_FIT_EVERY).ceil().max(1.0) as usize;
        (0..=steps).all(|i| {
            let feet = [0, 1, 2].map(|k| from[k] + (to[k] - from[k]) * i as f32 / steps as f32);
            leaf.iter().all(|t| body_distance(&self.params, feet, false, t) >= self.params.radius - 0.5)
        })
    }

    /// Door `index`, now `open` this far, swings the other way (`Sim::set_swing_axis`)
    pub fn turn_door_back(&mut self, index: usize, open: f32) {
        if let Some(body) = self.doors.get_mut(index) {
            body.door.turn_back();
            self.set_door_open(index, open);
        }
    }

    /// Put door `index` open this far (0 closed to 1 open), moving its triangles
    pub fn set_door_open(&mut self, index: usize, open: f32) {
        let Some(body) = self.doors.get(index) else { return };
        let (range, door) = (body.range.clone(), body.door.clone());
        let moved: Vec<Tri> = body.local.iter().zip(range.clone())
            .map(|(p, i)| placed_tri(&door, *p, open, self.tris[i].material))
            .collect();
        for (ti, new) in range.zip(moved) {
            self.replace_face(ti, new);
        }
        self.doors[index].bounds = triangle_bounds(self.tris[self.doors[index].range.clone()].iter());
    }

    /// Puts `new` in the place of face `ti`, off and hidden as that was
    fn replace_face(&mut self, ti: usize, new: Tri) {
        for c in self.cells_of(&self.tris[ti]) {
            self.cells[c].retain(|&t| t as usize != ti);
        }
        let Tri { off, hidden, room, .. } = self.tris[ti];
        self.solid.note_moved(room);
        self.tris[ti] = Tri { off, hidden, ..new };
        if let Some(b) = self.boxes.get_mut(ti) {
            *b = self.tris[ti].lies_in();
        }
        for c in self.cells_of(&self.tris[ti]) {
            self.cells[c].push(ti as u32);
        }
    }

    /// Takes door `index`'s leaf out of the level (destroyed), or puts it back: nothing walks into,
    /// shoots, sees or finds a leaf that is out
    pub fn set_door_gone(&mut self, index: usize, gone: bool) {
        let Some(body) = self.doors.get(index) else { return };
        for t in &mut self.tris[body.range.clone()] {
            t.off = gone;
        }
    }

    /// The grid cells a triangle covers
    fn cells_of(&self, t: &Tri) -> Vec<usize> {
        let xs = [t.a[0], t.b[0], t.c[0]];
        let zs = [t.a[2], t.b[2], t.c[2]];
        let (x0, x1) = (xs.iter().cloned().fold(f32::INFINITY, f32::min), xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max));
        let (z0, z1) = (zs.iter().cloned().fold(f32::INFINITY, f32::min), zs.iter().cloned().fold(f32::NEG_INFINITY, f32::max));
        let mut out = Vec::new();
        for r in self.row(z0)..=self.row(z1) {
            for c in self.col(x0)..=self.col(x1) {
                out.push(r * self.cols + c);
            }
        }
        out
    }

    /// With this on, a face left out of the solid rooms is no floor either: a body walking by itself stands only on
    /// the floors of its own rooms. Off by default; the sim turns it on around a body's own move.
    pub fn set_floors_follow_rooms(&mut self, on: bool) {
        self.floors_follow_rooms = on;
    }

    /// Make only the faces of these rooms solid (everything else, such as the glass,
    /// stays solid), or all of them with None. The level overlaps itself: the outside
    /// of a plane sits inside its cabin, so only the rooms around the player may count.
    pub fn set_active_rooms(&mut self, rooms: Option<&[u32]>) {
        let whole: Option<Vec<SolidRoom>> = rooms.map(|r| r.iter().map(|&n| SolidRoom::whole(n)).collect());
        self.set_solid_rooms(whole.as_deref());
    }

    /// Like `set_active_rooms`, but a room can be solid in part only (see `SolidRoom`)
    pub fn set_solid_rooms(&mut self, rooms: Option<&[SolidRoom]>) {
        let rooms = rooms.filter(|_| !self.every_room);
        let before = std::mem::replace(&mut self.solid.rooms, rooms.map(<[SolidRoom]>::to_vec));
        // From one set of rooms to another, and no face added since: only the rooms in either set change
        if let (Some(before), Some(rooms), true) = (before.as_deref(), rooms, self.solid.tris == self.tris.len()) {
            let mut touched: Vec<u32> = before.iter().chain(rooms).map(|r| r.room).collect();
            touched.sort_unstable();
            touched.dedup();
            for room in touched {
                let (was, is) = (entries_of(before, room), entries_of(rooms, room));
                // (a room that counts as it did hides the same faces, but for those moved since)
                let moved = self.solid.moved.iter().position(|&r| r == room);
                if was == is && moved.is_none() {
                    continue;
                }
                if let Some(k) = moved {
                    self.solid.moved.swap_remove(k);
                }
                let faces = self.solid.by_room.get(&room).map(Vec::as_slice).unwrap_or_default();
                // A room not there, or there whole, is told at once
                if is.is_empty() || is.iter().any(|r| r.keep.is_empty() && r.cut.is_empty() && r.holes.is_empty()) {
                    // (one answer for all its faces, as `hidden_in` gives it)
                    let hidden = is.is_empty() && room != NO_ROOM;
                    for &ti in faces {
                        self.tris[ti as usize].hidden = hidden;
                    }
                    continue;
                }
                let seen = self.solid.seen.entry(room).or_default();
                if let Some((_, hidden)) = seen.iter().find(|(as_then, _)| as_then.iter().eq(is.iter().copied())) {
                    for (&ti, &h) in faces.iter().zip(hidden) {
                        self.tris[ti as usize].hidden = h;
                    }
                    continue;
                }
                #[cfg(test)]
                FACES_WORKED_OUT.with(|n| n.set(n.get() + faces.len()));
                let hidden = faces.iter().map(|&ti| {
                    let t = &mut self.tris[ti as usize];
                    t.hidden = hidden_in(t, &is);
                    t.hidden
                }).collect();
                if seen.len() == SEEN_SETS {
                    seen.clear();
                }
                seen.push((is.into_iter().cloned().collect(), hidden));
            }
            return;
        }
        self.solid.by_room.clear();
        self.solid.moved.clear();
        self.solid.seen.clear();
        for (ti, t) in self.tris.iter_mut().enumerate() {
            t.hidden = hidden_by(t, rooms);
            self.solid.by_room.entry(t.room).or_default().push(ti as u32);
        }
        self.solid.tris = self.tris.len();
    }

    /// Takes from the level's `.sht` which faces of each room's own object (the one named as the
    /// room) are the room's floors. The original stands a body only on a room's listed floors: the
    /// other faces of the object that face up, its "static..." groups among them, hold no one up,
    /// such as cl04's sheet under the whole exterior just below its grass, which spans the cellar
    /// stairs, and the ground outside the play area, where a body is stopped at the edge of the
    /// listed floor. A room the file does not have, and every other object (furniture, doors,
    /// glass), keep all their faces that face up as floors. Nothing changes until `set_floor_list`
    /// turns the rule on.
    pub fn set_listed_floors(&mut self, level: &dyn crate::level::Level, sht: &crate::sht::Sht) {
        self.unlisted = vec![false; self.tris.len()];
        for (index, listed) in level.listed_floors(sht) {
            for (ti, &(o, g, i)) in self.sources.iter().enumerate() {
                if o == index {
                    self.unlisted[ti] = !listed.contains(&(g, i));
                }
            }
        }
    }

    /// Whether only the listed floors of the rooms' own objects hold a body up (`set_listed_floors`)
    pub fn set_floor_list(&mut self, on: bool) {
        self.floor_list = on;
    }

    /// Whether a body that stands stays on its floor at the edge: a step that ends over the seam
    /// allowance, a hair off the floor, no longer lets it fall for ever (`recording::Rules::floor_bound`)
    pub fn set_edge_hold(&mut self, on: bool) {
        self.edge_hold = on;
    }

    /// Whether there is no floor at all below `feet`, here or a hair to either side
    pub fn no_floor_below(&self, feet: V3) -> bool {
        self.bottomless(feet)
    }

    /// Whether any face at all lies straight below `at`, however steep, in any room: what keeps a launcher's round in the game
    pub fn face_below(&self, at: V3) -> bool {
        const DOWN: V3 = [0.0, -1.0, 0.0];
        self.tris_along(at, DOWN, f32::MAX).into_iter().map(|i| i as usize).any(|i| {
            let t = &self.tris[i];
            t.ray && !t.off && !self.glass_tris.contains(&i) && crate::combat::ray_triangle(at, DOWN, t.a, t.b, t.c).is_some()
        })
    }

    /// Whether only the listed floors hold a body up (`set_floor_list`)
    pub fn floor_list(&self) -> bool {
        self.floor_list
    }

    /// Whether the face at `ti` in `tris` may hold a body up, as far as the level and the floor list say
    fn listed_floor(&self, ti: usize) -> bool {
        !self.no_floor.get(ti).copied().unwrap_or(false) && !(self.floor_list && self.unlisted.get(ti).copied().unwrap_or(false))
    }

    /// The room whose floor is under `feet`: the first face below that faces up, whatever
    /// rooms are active, so it can be asked where the player stands before deciding what is
    /// solid. A ceiling is no floor: on rm11 the stairs of one room climb through the ceiling
    /// of another, which would otherwise be the nearest face under the feet.
    pub fn floor_room(&self, feet: [f32; 3]) -> Option<u32> {
        self.floor_rooms(feet).first().copied()
    }

    /// Every room with a floor at the height of the one under `feet`, in the order of their
    /// first triangle in the level. Two rooms can share a floor: rm02's deck is both the
    /// deck's (100) and the ship's outside's (605), at the same height.
    pub fn floor_rooms(&self, feet: [f32; 3]) -> Vec<u32> {
        // A ray straight down meets only triangles over that point so only the
        // grid cells around it need inspection
        let origin = [feet[0], feet[1] + 60.0, feet[2]];
        let mut hits: Vec<(f32, usize, u32)> = Vec::new();
        let boxed = self.boxes.len() == self.tris.len();
        for r in self.row(feet[2] - 1.0)..=self.row(feet[2] + 1.0) {
            for c in self.col(feet[0] - 1.0)..=self.col(feet[0] + 1.0) {
                for &ti in &self.cells[r * self.cols + c] {
                    let ti = ti as usize;
                    let t = &self.tris[ti];
                    // Nor is a face tried that does not lie over or under the point
                    let b = if boxed { self.boxes[ti] } else { t.lies_in() };
                    if b[0] > feet[0] + 1.0 || b[3] < feet[0] - 1.0 || b[2] > feet[2] + 1.0 || b[5] < feet[2] - 1.0 {
                        continue;
                    }
                    if t.off || t.n[1] <= 0.0 || !self.listed_floor(ti) {
                        continue;
                    }
                    if let Some(d) = crate::combat::ray_triangle(origin, [0.0, -1.0, 0.0], t.a, t.b, t.c) {
                        if d <= 220.0 {
                            hits.push((d, ti, t.room));
                        }
                    }
                }
            }
        }
        let Some(nearest) = hits.iter().map(|h| h.0).reduce(f32::min) else { return Vec::new() };
        hits.retain(|h| h.0 <= nearest + SAME_FLOOR && h.2 != NO_ROOM);
        hits.sort_by_key(|h| h.1);
        let mut rooms: Vec<u32> = Vec::new();
        for (_, _, room) in hits {
            if !rooms.contains(&room) {
                rooms.push(room);
            }
        }
        rooms
    }

    /// Whether a face can currently stop the body from the side
    fn stops_body(&self, t: &Tri) -> bool {
        t.wall && !t.off && !t.hidden && !(t.ajar && self.open_leaves)
    }

    /// Puts a face in the world after its making, in the cells it reaches over
    fn push_face(&mut self, t: Tri) -> usize {
        let i = self.tris.len();
        let lo = |k: usize| t.a[k].min(t.b[k]).min(t.c[k]);
        let hi = |k: usize| t.a[k].max(t.b[k]).max(t.c[k]);
        for r in self.row(lo(2))..=self.row(hi(2)) {
            for c in self.col(lo(0))..=self.col(hi(0)) {
                self.cells[r * self.cols + c].push(i as u32);
            }
        }
        if self.boxes.len() == i {
            self.boxes.push(t.lies_in());
        }
        self.tris.push(t);
        i
    }

    /// Adds the objects of the map with records, whole, in the order `set_object_stage` takes them: after all else, so
    /// that a world without them is the same as before
    pub fn add_objects(&mut self, bodies: Vec<ObjectBody>) {
        for body in bodies {
            let room = body.room.unwrap_or(NO_ROOM);
            let ray: [std::ops::Range<usize>; 2] = std::array::from_fn(|stage| {
                let first = self.tris.len();
                for f in &body.ray[stage] {
                    let [a, b, c] = f.corners;
                    let i = self.push_face(Tri { a, b, c, n: f.normal, off: stage != 0, ajar: false, hidden: false, material: f.material, room, wall: false, ray: true, passes: 0 });
                    self.blast_kind.resize(i, LEVEL_FACE);
                    self.blast_kind.push(if body.shields[stage] { OBJECT_FACE } else { SOFT_FACE });
                    self.no_floor.resize(i, false);
                    self.no_floor.push(true);
                    if body.one_sided {
                        self.one_sided.insert(i);
                    }
                }
                first..self.tris.len()
            });
            let first = self.tris.len();
            for f in &body.way {
                let [a, b, c] = f.corners;
                let i = self.push_face(Tri { a, b, c, n: f.normal, off: false, ajar: false, hidden: false, material: usize::MAX, room, wall: true, ray: false, passes: 0 });
                self.no_floor.resize(i, false);
                self.no_floor.push(true);
                self.way_only.insert(i);
            }
            self.things.push(Thing { ray, way: first..self.tris.len(), walk: body.walk, stage: 0 });
        }
        self.solid = SolidState::default();
    }

    /// Makes object `k` whole (0), broken (1) or gone (`GONE`)
    pub fn set_object_stage(&mut self, k: usize, stage: usize) {
        let Some(thing) = self.things.get_mut(k) else { return };
        thing.stage = stage;
        let (ray, way) = (thing.ray.clone(), thing.way.clone());
        for (s, range) in ray.into_iter().enumerate() {
            self.tris[range].iter_mut().for_each(|t| t.off = s != stage);
        }
        self.tris[way].iter_mut().for_each(|t| t.off = stage == GONE);
    }

    /// Takes object `k` out of the rays, or puts it back as it stands, for a bullet that goes on through it
    pub fn set_object_ray(&mut self, k: usize, on: bool) {
        let Some(range) = self.things.get(k).and_then(|t| t.ray.get(t.stage).cloned()) else { return };
        self.tris[range].iter_mut().for_each(|t| t.off = !on);
    }

    /// Object `k`, with all the world holds of it, down by `dy` from where it was. Straight down or up, so that its
    /// faces stay in their cells
    pub fn move_object(&mut self, k: usize, dy: f32) {
        let Some(thing) = self.things.get_mut(k) else { return };
        for corners in thing.walk.iter_mut().flatten() {
            corners.iter_mut().for_each(|c| c[1] += dy);
        }
        let ranges = [thing.ray[0].clone(), thing.ray[1].clone(), thing.way.clone()];
        for range in ranges {
            for t in &mut self.tris[range] {
                (t.a[1], t.b[1], t.c[1]) = (t.a[1] + dy, t.b[1] + dy, t.c[1] + dy);
                self.solid.note_moved(t.room);
            }
        }
    }

    /// How far under `from`, no more than `length`, the first face is that stops a falling thing: of `rooms` and of
    /// no room if given, whichever rooms are solid around the players
    pub fn fall_hit(&self, from: V3, length: f32, rooms: Option<&[u32]>) -> Option<f32> {
        const DOWN: V3 = [0.0, -1.0, 0.0];
        let counts = |_: usize, t: &Tri| t.ray && !t.off && rooms.is_none_or(|r| self.among(t, r));
        self.nearest_where(from, DOWN, length, 0, counts).map(|(d, _)| d)
    }

    /// The object the face `i` of `tris` is of
    fn thing_of(&self, i: usize) -> Option<usize> {
        // The objects' faces lie one object after another
        let k = self.things.partition_point(|t| t.way.end <= i);
        self.things.get(k).filter(|t| t.ray[0].start <= i).map(|_| k)
    }

    /// Where the objects put a man of `radius` and `height` with his feet at `p`, and whether any did
    fn off_objects(&self, p: V3, radius: f32, height: f32) -> (V3, bool) {
        let (mut at, mut touched) = (p, false);
        for thing in &self.things {
            let Some(Some(corners)) = thing.walk.get(thing.stage) else { continue };
            if let Some(to) = kept_off(&outline(corners, p[1], p[1] + height), [at[0], at[2]], radius) {
                (at[0], at[2]) = (to[0], to[1]);
                touched = true;
            }
        }
        (at, touched)
    }

    /// What goes through the faces of a MAP material
    fn material_passes(&self, material: usize) -> u8 {
        let forgotten = if self.rail_gaps && self.forgotten.contains(&material) { BULLETS | BLASTS } else { 0 };
        self.passes.get(material).copied().unwrap_or(0) | forgotten
    }

    /// `material_passes` of every material
    fn all_passes(&self) -> Vec<u8> {
        (0..self.passes.len()).map(|m| self.material_passes(m)).collect()
    }

    /// Whether a face can currently stop a ray
    fn stops_rays(&self, t: &Tri) -> bool {
        t.ray && !t.off && !t.hidden
    }

    /// The nearest face within `max_dist` along the unit vector `dir` from `origin`, solid from
    /// both sides, leaving out those that let `through` pass (`BULLETS`, `GRENADES`, `BLASTS`,
    /// or 0). With `body` it is the walls instead of the faces that stop rays.
    fn nearest(&self, origin: V3, dir: V3, max_dist: f32, through: u8, body: bool) -> Option<(f32, usize)> {
        self.nearest_where(origin, dir, max_dist, through, |_, t| if body { self.stops_body(t) } else { self.stops_rays(t) })
    }

    /// As `nearest`, over the faces `counts` lets in: how far, and which face (into `tris`)
    fn nearest_where(&self, origin: V3, dir: V3, max_dist: f32, through: u8, counts: impl Fn(usize, &Tri) -> bool) -> Option<(f32, usize)> {
        // How far past a face the walk goes on before that face is the answer: the unit within which a face
        // passed makes it a copy, and as much again for the arithmetic
        const PAST: f32 = 2.0;
        let mut stops: Vec<(f32, usize, &Tri)> = Vec::new();
        let mut passed: Vec<(f32, &Tri)> = Vec::new();
        // The exterior repeats faces of the rooms inside it without their flags (rm15's room 507
        // has room 504's camouflage net, triangulated in part another way). The original meets
        // only the room a shot is in, but here every room around the player counts, so a face
        // lets through what another room's face of the same material, where the shot crosses
        // both, does. A different surface laid over one (the rail on rm06's railing) still stops it.
        let nearest = |stops: &[(f32, usize, &Tri)], passed: &[(f32, &Tri)]| {
            let copy = |(d, _, t): &&(f32, usize, &Tri)| passed.iter().any(|(e, p)| (d - e).abs() < 1.0 && p.material == t.material && p.room != t.room);
            stops.iter().filter(|h| !copy(h)).min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1))).map(|&(d, i, _)| (d, i))
        };
        // Stopping short holds only for a ray from over the grid: a face beyond the grid is listed in a
        // cell at its edge, which such a ray comes to last
        let over = |o: f32, lo: f32, cells: usize| o >= lo && o <= lo + cells as f32 * self.cell;
        let short = over(origin[0], self.min_x, self.cols) && over(origin[2], self.min_z, self.rows);
        // The box the ray lies in from `from` to `to` along it, a unit wider all round: no face wholly outside it is
        // met there
        let lies_in = |from: f32, to: f32| -> (V3, V3) {
            let ends = |k: usize| (origin[k] + dir[k] * from, origin[k] + dir[k] * to);
            ([0, 1, 2].map(|k| ends(k).0.min(ends(k).1) - 1.0), [0, 1, 2].map(|k| ends(k).0.max(ends(k).1) + 1.0))
        };
        let mut came = 0.0f32;
        let boxed = self.boxes.len() == self.tris.len();
        self.walk_cells(origin, dir, max_dist, |cell, left| {
            // A face is listed in every cell it lies in, so here only the part of the ray over this cell counts. The
            // cells at the grid's edge also list what lies beyond it: there the whole ray does.
            let (c, r) = (cell % self.cols, cell / self.cols);
            let inner = short && c > 0 && r > 0 && c + 1 < self.cols && r + 1 < self.rows;
            let (low, high) = if inner { lies_in((came - 1.0).max(0.0), (left + 1.0).min(max_dist)) } else { lies_in(0.0, max_dist) };
            came = left;
            // (all six are compared at once, which costs less than stopping at the first that tells)
            let outside = |b: &[f32; 6]| (b[3] < low[0]) | (b[4] < low[1]) | (b[5] < low[2]) | (b[0] > high[0]) | (b[1] > high[1]) | (b[2] > high[2]);
            // (a face in several cells is met in each, to the same answer)
            for &i in &self.cells[cell] {
                let i = i as usize;
                if boxed && outside(&self.boxes[i]) {
                    continue;
                }
                let t = &self.tris[i];
                // (where it lies and whether it counts cost less to tell than whether the ray meets it)
                if !boxed && outside(&t.lies_in()) || !counts(i, t) {
                    continue;
                }
                let Some(d) = crate::combat::ray_triangle(origin, dir, t.a, t.b, t.c).filter(|&d| d <= max_dist) else { continue };
                if self.one_sided.contains(&i) && dot(t.n, dir) >= 0.0 {
                    continue;
                }
                let passes = if self.door_tris.contains(&i) { self.door_passes(i) } else { t.passes | self.material_passes(t.material) };
                let card = if self.leaves && through & (SHOT | LOOK) != 0 { self.leaf_cards.get(&i) } else { None };
                let goes_by = match card {
                    Some(card) if through & LOOK != 0 => !card.solid_at([t.a, t.b, t.c], add(origin, scale(dir, d))),
                    Some(_) => true,
                    None => passes & through != 0,
                };
                if goes_by { passed.push((d, t)) } else { stops.push((d, i, t)) }
            }
            // Whatever the cells further on hold lies further off
            short && nearest(&stops, &passed).is_some_and(|(d, _)| left > d + PAST)
        });
        nearest(&stops, &passed)
    }

    /// The triangles in the grid cells the ray from `origin` along `dir` crosses within
    /// `max_dist`, each once: those it can meet
    fn tris_along(&self, origin: V3, dir: V3, max_dist: f32) -> Vec<u32> {
        let mut out = Vec::new();
        self.walk_cells(origin, dir, max_dist, |cell, _| {
            out.extend_from_slice(&self.cells[cell]);
            false
        });
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The grid cells the ray from `origin` along `dir` crosses within `max_dist`, nearest first, each given
    /// to `visit` with how far along the ray it is left, until `visit` says that is enough
    fn walk_cells(&self, origin: V3, dir: V3, max_dist: f32, mut visit: impl FnMut(usize, f32) -> bool) {
        let (dx, dz) = (dir[0] * max_dist, dir[2] * max_dist);
        // The part of the ray over the grid, a cell wider all round, as a share of it
        let (w, h) = (self.cols as f32 * self.cell, self.rows as f32 * self.cell);
        let (mut t0, mut t1) = (0.0f32, 1.0f32);
        for (o, d, lo, hi) in [(origin[0], dx, self.min_x - self.cell, self.min_x + w + self.cell), (origin[2], dz, self.min_z - self.cell, self.min_z + h + self.cell)] {
            if d.abs() < 1e-6 {
                if o < lo || o > hi {
                    return;
                }
                continue;
            }
            let (a, b) = ((lo - o) / d, (hi - o) / d);
            t0 = t0.max(a.min(b));
            t1 = t1.min(a.max(b));
        }
        if t0 > t1 {
            return;
        }
        // From cell to cell, crossing whichever side comes first
        let (x, z) = (origin[0] + dx * t0, origin[2] + dz * t0);
        let (mut c, mut r) = (self.col(x) as i64, self.row(z) as i64);
        let (ec, er) = (self.col(origin[0] + dx * t1) as i64, self.row(origin[2] + dz * t1) as i64);
        let side = |o: f32, d: f32, lo: f32, at: i64| -> (i64, f32, f32) {
            if d.abs() < 1e-6 {
                return (0, f32::INFINITY, f32::INFINITY);
            }
            let step = if d > 0.0 { 1 } else { -1 };
            let edge = lo + (at + if d > 0.0 { 1 } else { 0 }) as f32 * self.cell;
            (step, (edge - o) / d, self.cell / d.abs())
        };
        let (sc, mut tc, dc) = side(origin[0], dx, self.min_x, c);
        let (sr, mut tr, dr) = side(origin[2], dz, self.min_z, r);
        for _ in 0..self.cols + self.rows + 2 {
            let done = visit(r as usize * self.cols + c as usize, tc.min(tr) * max_dist);
            if done || (c == ec && r == er) || tc.min(tr) > t1 {
                break;
            }
            if tc < tr {
                c += sc;
                tc += dc;
            } else {
                r += sr;
                tr += dr;
            }
            if c < 0 || r < 0 || c >= self.cols as i64 || r >= self.rows as i64 {
                break;
            }
        }
    }

    /// Distance along the unit vector `dir` from `origin` to the nearest
    /// triangle in the level within `max_dist`, treating every triangle as
    /// solid from both sides (used for line of sight).
    pub fn raycast(&self, origin: [f32; 3], dir: [f32; 3], max_dist: f32) -> Option<f32> {
        self.nearest(origin, dir, max_dist, 0, false).map(|(d, _)| d)
    }

    /// Like `raycast_hit`, against the level's own faces only: doors and panes do not count
    pub fn level_raycast(&self, origin: [f32; 3], dir: [f32; 3], max_dist: f32) -> Option<RayHit> {
        self.nearest_where(origin, dir, max_dist, 0, |i, t| self.stops_rays(t) && !self.door_tris.contains(&i) && !self.glass_tris.contains(&i))
            .map(|(d, i)| self.ray_hit(d, i, dir))
    }

    /// Like `raycast`, against the walls instead: for feeling the way, where a tree is no wall
    /// and an unseen post is
    pub fn body_raycast(&self, origin: [f32; 3], dir: [f32; 3], max_dist: f32) -> Option<f32> {
        self.nearest(origin, dir, max_dist, 0, true).map(|(d, _)| d)
    }

    /// Whether a standing body of the given radius can sweep straight to a room sector.
    pub(crate) fn clear_body_sweep(&self, from: V3, to: V3, radius: f32) -> bool {
        let params = Params { radius, ..self.params };
        let min_x = from[0].min(to[0]) - radius;
        let max_x = from[0].max(to[0]) + radius;
        let min_z = from[2].min(to[2]) - radius;
        let max_z = from[2].max(to[2]) + radius;
        (self.row(min_z)..=self.row(max_z)).all(|row| {
            (self.col(min_x)..=self.col(max_x)).all(|col| {
                self.cells[row * self.cols + col].iter().all(|&i| {
                    let t = &self.tris[i as usize];
                    !self.stops_body(t) || swept_body_distance(&params, from, to, t) >= radius
                })
            })
        })
    }

    /// The solid triangles in the grid cells within `radius` of `center` (a square, so some
    /// are farther than that), each once
    pub fn solid_tris_near(&self, center: V3, radius: f32) -> Vec<[V3; 3]> {
        self.solid_near(center, radius).into_iter().map(|i| &self.tris[i]).map(|t| [t.a, t.b, t.c]).collect()
    }

    /// As `solid_tris_near`, of room number `room` only. A face of no room (a door's leaf, a pane) is among them
    /// when nothing solid stands between it and `center`.
    pub fn solid_tris_of_room(&self, room: u32, center: V3, radius: f32) -> Vec<[V3; 3]> {
        let open = |t: &Tri| {
            let middle = scale(add(add(t.a, t.b), t.c), 1.0 / 3.0);
            let d = sub(middle, center);
            let dist = dot(d, d).sqrt();
            dist <= 4.0 || self.raycast(center, scale(d, 1.0 / dist), dist - 4.0).is_none()
        };
        self.solid_near(center, radius).into_iter().map(|i| &self.tris[i])
            .filter(|t| t.room == room || (t.room == NO_ROOM && open(t)))
            .map(|t| [t.a, t.b, t.c]).collect()
    }

    /// The drawn faces of room number `room` that face up, in the grid cells within `radius` of
    /// `center`, whichever rooms are active
    pub fn room_floors(&self, room: u32, center: V3, radius: f32) -> Vec<[V3; 3]> {
        let mut near: Vec<usize> = Vec::new();
        for r in self.row(center[2] - radius)..=self.row(center[2] + radius) {
            for c in self.col(center[0] - radius)..=self.col(center[0] + radius) {
                near.extend(self.cells[r * self.cols + c].iter().map(|&i| i as usize));
            }
        }
        near.sort_unstable();
        near.dedup();
        near.into_iter().map(|i| &self.tris[i]).filter(|t| t.room == room && t.ray && !t.off && t.n[1] > 0.0).map(|t| [t.a, t.b, t.c]).collect()
    }

    /// `at` pushed out of the level's faces to `radius` from those it is in front of
    pub fn push_out(&self, at: V3, radius: f32) -> V3 {
        let mut near: Vec<usize> = Vec::new();
        for r in self.row(at[2] - radius)..=self.row(at[2] + radius) {
            for c in self.col(at[0] - radius)..=self.col(at[0] + radius) {
                near.extend(self.cells[r * self.cols + c].iter().map(|&i| i as usize));
            }
        }
        near.sort_unstable();
        near.dedup();
        // One pass: each face moves the point the later ones see
        let (mut p, mut best) = (at, radius);
        for i in near {
            let t = &self.tris[i];
            if !self.stops_rays(t) || self.door_tris.contains(&i) || dot(sub(p, t.a), t.n) <= 0.0 {
                continue;
            }
            let q = closest_on_triangle(p, t);
            let far = len(sub(p, q));
            if far < best {
                best = far;
                p = add(q, scale(t.n, radius));
            }
        }
        p
    }

    /// The indices of the solid triangles in the grid cells within `radius` of `center`, each once
    fn solid_near(&self, center: V3, radius: f32) -> Vec<usize> {
        let mut near: Vec<usize> = Vec::new();
        for r in self.row(center[2] - radius)..=self.row(center[2] + radius) {
            for c in self.col(center[0] - radius)..=self.col(center[0] + radius) {
                near.extend(self.cells[r * self.cols + c].iter().map(|&i| i as usize));
            }
        }
        near.sort_unstable();
        near.dedup();
        near.retain(|&i| self.stops_rays(&self.tris[i]));
        near
    }

    /// The faces a body's walls are made of (every room's, whether or not the solid set in force
    /// leaves the room out), floors and ceilings left out, that cut a body's upright cylinder of
    /// `radius` from step height (`Params::step_up`) above `feet` to `height` above them: what a
    /// body standing in a prop or a wall cuts. A dev check: nothing in the game reads it. Each
    /// face once, with the least flat distance from the body's axis to its part within that height.
    pub fn body_overlap(&self, feet: V3, height: f32, radius: f32) -> Vec<Overlap> {
        let (lo, hi) = (feet[1] + self.params.step_up, feet[1] + height);
        let mut near: Vec<usize> = Vec::new();
        for r in self.row(feet[2] - radius)..=self.row(feet[2] + radius) {
            for c in self.col(feet[0] - radius)..=self.col(feet[0] + radius) {
                near.extend(self.cells[r * self.cols + c].iter().map(|&i| i as usize));
            }
        }
        near.sort_unstable();
        near.dedup();
        let mut out = Vec::new();
        for i in near {
            let t = &self.tris[i];
            if !t.wall || t.off || t.n[1].abs() >= OVERLAP_STEEP {
                continue;
            }
            let part = clip_to_band([t.a, t.b, t.c], lo, hi);
            if part.is_empty() {
                continue;
            }
            let gap = flat_distance_to_polygon(feet, &part);
            if gap < radius {
                out.push(Overlap { material: (t.material != usize::MAX).then_some(t.material), room: (t.room != NO_ROOM).then_some(t.room), gap, culled: t.hidden });
            }
        }
        out
    }

    /// A ray caster for many rays near one spot: only the solid triangles within `radius` of
    /// `center` are kept, so each ray costs a few hundred tests and not the whole level. It
    /// takes an origin, a unit direction and a longest distance, like `raycast`, and is only
    /// right for rays that stay within `radius` of `center`; one that leaves it may miss what is out there.
    pub fn local_raycaster(&self, center: V3, radius: f32) -> Box<dyn Fn(V3, V3, f32) -> Option<f32>> {
        let tris = self.solid_tris_near(center, radius);
        Box::new(move |origin, dir, max_dist| {
            tris.iter()
                .filter_map(|t| crate::combat::ray_triangle(origin, dir, t[0], t[1], t[2]))
                .filter(|&d| d <= max_dist)
                .reduce(f32::min)
        })
    }

    /// Like `raycast`, but says what was hit: how far, which way the surface faces and its material
    /// The first face straight below `from` within `max`: how far, its normal and whether its group is ground however steep
    pub fn ground_below(&self, from: V3, max: f32) -> Option<(f32, V3, bool)> {
        const DOWN: V3 = [0.0, -1.0, 0.0];
        let (dist, i) = self.nearest(from, DOWN, max, 0, false)?;
        Some((dist, self.ray_hit(dist, i, DOWN).normal, self.any_slope.get(i).copied().unwrap_or(false)))
    }

    pub fn raycast_hit(&self, origin: [f32; 3], dir: [f32; 3], max_dist: f32) -> Option<RayHit> {
        self.hit(origin, dir, max_dist, 0)
    }

    /// What a bullet strikes: as `raycast_hit`, through the faces bullets pass (a chain fence)
    pub fn bullet_hit(&self, origin: [f32; 3], dir: [f32; 3], max_dist: f32) -> Option<RayHit> {
        self.hit(origin, dir, max_dist, BULLETS | SHOT)
    }

    /// As `bullet_hit`, for whether something is seen along the line: unbroken glass hides it
    pub fn bullet_look_hit(&self, origin: V3, dir: V3, max_dist: f32) -> Option<RayHit> {
        self.hit(origin, dir, max_dist, BULLETS | LOOK)
    }

    /// What a grenade strikes: as `raycast_hit`, through the faces grenades pass (a railing)
    pub fn grenade_hit(&self, origin: [f32; 3], dir: [f32; 3], max_dist: f32) -> Option<RayHit> {
        self.hit(origin, dir, max_dist, GRENADES)
    }

    /// What goes through the leaf whose triangle is `tris[i]`: a blast through a swinging door,
    /// and for a door whose leaf is a polygon body to rays (its 3D collision type), what the face's
    /// texture lets through. A box leaf lets through nothing its texture says (BT02's paper
    /// doors are `gunpass`, but a box: bullets go through them only by `door::pierces`).
    /// No polygon leaf in the game's levels has a face that lets bullets or grenades through
    /// (`door::tests::door_census`), so the polygon rule changes nothing there yet; which body the
    /// original gives a polygon door is not settled, and a doorway such a face opened would still
    /// be shut to rays (`Sim::ray_portals` opens only those of leaves with no body for rays).
    fn door_passes(&self, i: usize) -> u8 {
        let Some(door) = self.doors.iter().find(|d| d.range.contains(&i)) else { return 0 };
        let blast = if matches!(door.door.motion, crate::door::Motion::Swing { .. }) { BLASTS } else { 0 };
        let t = &self.tris[i];
        let texture = if door.door.ray_body == crate::door::RayBody::Polygon { t.passes | self.material_passes(t.material) } else { 0 };
        blast | texture
    }

    /// What stops a blast on its way out: as `raycast_hit`, through the faces bullets pass and
    /// the swinging doors
    pub fn blast_hit(&self, origin: [f32; 3], dir: [f32; 3], max_dist: f32) -> Option<RayHit> {
        self.hit(origin, dir, max_dist, BLASTS)
    }

    /// How far along the unit vector `dir` from `origin` a blast is first stopped, within `max_dist`, as the
    /// original stops it: by a level face from its front only, whatever its texture lets through; by a door's leaf
    /// only where `stops` says the door (as `doors` counts them) does; by no pane, and by no object of the map that
    /// can be destroyed. Only the faces of `rooms`, and of no room, count, or every room's with none given, whichever
    /// rooms are solid around the players.
    pub fn blast_line(&self, origin: V3, dir: V3, max_dist: f32, rooms: Option<&[u32]>, stops: &dyn Fn(usize) -> bool) -> Option<f32> {
        self.original_line(origin, dir, max_dist, rooms, stops).map(|(d, ..)| d)
    }

    /// How far the level face that hides a flash is, along `dir` from `origin` within `max_dist`: the first thing a
    /// blast's line meets (`blast_line`), when that is a face of the level. A door or an object that stops a blast and
    /// stands before the wall hides no one.
    pub fn flash_line(&self, origin: V3, dir: V3, max_dist: f32, rooms: Option<&[u32]>, stops: &dyn Fn(usize) -> bool) -> Option<f32> {
        self.original_line(origin, dir, max_dist, rooms, stops).filter(|&(_, level, _)| level).map(|(d, ..)| d)
    }

    /// The material of the first thing on a blast's line (`blast_line`), for the run's log
    pub fn blast_stopper(&self, origin: V3, dir: V3, max_dist: f32, rooms: Option<&[u32]>, stops: &dyn Fn(usize) -> bool) -> Option<usize> {
        self.original_line(origin, dir, max_dist, rooms, stops).map(|(_, _, i)| self.tris[i].material)
    }

    /// Whether the line along the unit vector `dir` from `origin` meets, within `max_dist`, the leaf of a door that `shut` says is
    /// one to ask about, among the faces of `rooms` as in `blast_line`
    pub fn leaf_on_line(&self, origin: V3, dir: V3, max_dist: f32, rooms: Option<&[u32]>, shut: &dyn Fn(usize) -> bool) -> bool {
        self.tris_along(origin, dir, max_dist).into_iter().map(|i| i as usize).any(|i| {
            let t = &self.tris[i];
            // What `shut` says costs more than the face does: asked only of a door the line meets
            self.door_of(i).is_some_and(|d| t.ray && !t.off && rooms.is_none_or(|r| self.among(t, r))
                && crate::combat::ray_triangle(origin, dir, t.a, t.b, t.c).is_some_and(|d| d <= max_dist) && shut(d))
        })
    }

    /// The door whose leaf the face `i` of `tris` is of
    fn door_of(&self, i: usize) -> Option<usize> {
        if !self.door_tris.contains(&i) {
            return None;
        }
        // The doors' faces lie one door after another
        let d = self.doors.partition_point(|d| d.range.end <= i);
        self.doors.get(d).filter(|door| door.range.contains(&i)).map(|_| d)
    }

    /// The first thing on a blast's line, whether it is a face of the level itself, and which of `tris` it is
    fn original_line(&self, origin: V3, dir: V3, max_dist: f32, rooms: Option<&[u32]>, stops: &dyn Fn(usize) -> bool) -> Option<(f32, bool, usize)> {
        self.tris_along(origin, dir, max_dist).into_iter().filter_map(|i| {
            let i = i as usize;
            let t = &self.tris[i];
            if self.glass_tris.contains(&i) || !t.ray || t.off || !rooms.is_none_or(|r| self.among(t, r)) {
                return None;
            }
            let kind = self.blast_kind.get(i).copied().unwrap_or(LEVEL_FACE);
            let level = match self.door_of(i) {
                Some(d) if stops(d) => false,
                None if kind != SOFT_FACE && dot(t.n, sub(origin, t.a)) > 0.0 => kind == LEVEL_FACE,
                _ => return None,
            };
            crate::combat::ray_triangle(origin, dir, t.a, t.b, t.c).filter(|&d| d <= max_dist).map(|d| (d, level, i))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// What stops a shot a player fires, for a shooter that wants to know before it fires: as
    /// `bullet_hit`, over every face of the level, except unbroken glass, which a bullet breaks
    /// and goes on through
    pub fn shot_hit(&self, origin: V3, dir: V3, max_dist: f32) -> Option<RayHit> {
        let counts = |i: usize, t: &Tri| !self.glass_tris.contains(&i) && self.stops_rays(t);
        self.nearest_where(origin, dir, max_dist, BULLETS | SHOT, counts).map(|(dist, i)| self.ray_hit(dist, i, dir))
    }

    /// What stops a straight line from `origin` along `dir` within `max_dist`: the faces that stop
    /// rays as the game takes them now (the rooms that count around the players, the doors as they
    /// stand), but not glass, nor the faces bullets pass (a chain fence). For a check made apart
    /// from the game's own sight and shot tests (the scorer's line of sight, see `score`).
    pub fn line_hit(&self, origin: V3, dir: V3, max_dist: f32) -> Option<RayHit> {
        let counts = |i: usize, t: &Tri| !self.glass_tris.contains(&i) && self.stops_rays(t);
        self.nearest_where(origin, dir, max_dist, BULLETS | LOOK, counts).map(|(dist, t)| self.ray_hit(dist, t, dir))
    }

    /// As `line_hit`, past the leaves of the doors `pierced` (as `doors` counts them): for a bullet's
    /// path, which went through those doors (`door::pierces`); every other leaf still counts
    pub fn line_hit_past(&self, origin: V3, dir: V3, max_dist: f32, pierced: &[usize]) -> Option<RayHit> {
        let skipped: Vec<std::ops::Range<usize>> = pierced.iter().filter_map(|&d| self.doors.get(d)).map(|b| b.range.clone()).collect();
        let counts = |i: usize, t: &Tri| !self.glass_tris.contains(&i) && !skipped.iter().any(|r| r.contains(&i)) && self.stops_rays(t);
        self.nearest_where(origin, dir, max_dist, BULLETS | SHOT, counts).map(|(dist, t)| self.ray_hit(dist, t, dir))
    }

    /// The faces a bullet from `origin` along `dir` goes through within `max_dist` (those bullets
    /// pass, such as a chain fence), nearest first: how far along, and the material. Glass and door
    /// leaves are not among them. For the record of a shot.
    pub fn passes_along(&self, origin: V3, dir: V3, max_dist: f32) -> Vec<(f32, usize)> {
        let mut out: Vec<(f32, usize)> = self.tris_along(origin, dir, max_dist).into_iter()
            .map(|i| (i as usize, &self.tris[i as usize]))
            .filter(|(i, t)| t.ray && !t.off && !self.glass_tris.contains(i) && !self.door_tris.contains(i))
            .filter(|(i, t)| (self.leaves && self.leaf_cards.contains_key(i)) || (t.passes | self.material_passes(t.material)) & BULLETS != 0)
            .filter_map(|(_, t)| crate::combat::ray_triangle(origin, dir, t.a, t.b, t.c).filter(|&d| d <= max_dist).map(|d| (d, t.material)))
            .collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        // A face listed twice (both its sides) is one
        out.dedup_by(|a, b| (a.0 - b.0).abs() < 1.0 && a.1 == b.1);
        out
    }

    /// Whether the face `t` is one of those of `rooms`, or of none
    fn among(&self, t: &Tri, rooms: &[u32]) -> bool {
        self.every_room || t.room == NO_ROOM || rooms.contains(&t.room)
    }

    /// What a bullet strikes as `bullet_hit` does, but among the faces of `rooms` only (and
    /// those of no room), whichever rooms are solid around the players: for a line between two
    /// places far from them (see `Visibility::rooms_along`)
    pub fn bullet_hit_in(&self, origin: V3, dir: V3, max_dist: f32, rooms: &[u32]) -> Option<RayHit> {
        let counts = |_: usize, t: &Tri| t.ray && !t.off && self.among(t, rooms);
        self.nearest_where(origin, dir, max_dist, BULLETS | SHOT, counts).map(|(dist, i)| self.ray_hit(dist, i, dir))
    }

    /// What stands between a man's body and a limb of his (`Sim::past_wall`): as
    /// `bullet_hit_past_glass`, with a door's leaf still there while a round that went through it
    /// flies on
    pub fn barrier_hit_in(&self, origin: V3, dir: V3, max_dist: f32, rooms: &[u32]) -> Option<RayHit> {
        let leaf = |i: usize| self.doors.iter().any(|d| d.door.ray_body != crate::door::RayBody::None && d.range.contains(&i));
        let counts = |i: usize, t: &Tri| !self.glass_tris.contains(&i) && !t.off && (t.room == NO_ROOM || rooms.contains(&t.room)) && (t.ray || self.door_tris.contains(&i) && leaf(i));
        self.nearest_where(origin, dir, max_dist, BULLETS | SHOT, counts).map(|(dist, i)| self.ray_hit(dist, i, dir))
    }

    /// As `bullet_hit_in`, past unbroken glass, which a bullet breaks and goes on through
    pub fn bullet_hit_past_glass(&self, origin: V3, dir: V3, max_dist: f32, rooms: &[u32]) -> Option<RayHit> {
        let counts = |i: usize, t: &Tri| t.ray && !t.off && (t.room == NO_ROOM || rooms.contains(&t.room)) && !self.glass_tris.contains(&i);
        self.nearest_where(origin, dir, max_dist, BULLETS | SHOT, counts).map(|(dist, i)| self.ray_hit(dist, i, dir))
    }

    /// What stops a sound's ray: the faces of `rooms` and of no room, from both sides, leaving
    /// out those a sound passes: the faces bullets pass and the faces grenades pass. (The faces
    /// the sound ray's other pass bits stand for are not known, so they stop it.)
    pub fn sound_hit_in(&self, origin: V3, dir: V3, max_dist: f32, rooms: &[u32]) -> Option<RayHit> {
        let counts = |_: usize, t: &Tri| t.ray && !t.off && self.among(t, rooms);
        self.nearest_where(origin, dir, max_dist, BULLETS | GRENADES, counts).map(|(dist, i)| self.ray_hit(dist, i, dir))
    }

    /// How far the nearest face of `room` is, from either side, of the faces that stop rays
    pub fn room_hit(&self, origin: V3, dir: V3, max_dist: f32, room: u32) -> Option<f32> {
        self.nearest_where(origin, dir, max_dist, 0, |_, t| t.ray && !t.off && (self.every_room || t.room == room)).map(|(d, _)| d)
    }

    /// How far the nearest face is that belongs to no room, of those that stop rays
    pub fn roomless_hit(&self, origin: V3, dir: V3, max_dist: f32) -> Option<f32> {
        self.room_hit(origin, dir, max_dist, NO_ROOM)
    }

    /// As `bullet_hit_in` with leaves as solid as ever: for what is heard, and for the camera
    pub fn heard_hit_in(&self, origin: V3, dir: V3, max_dist: f32, rooms: &[u32]) -> Option<RayHit> {
        let counts = |_: usize, t: &Tri| t.ray && !t.off && self.among(t, rooms);
        self.nearest_where(origin, dir, max_dist, BULLETS, counts).map(|(dist, i)| self.ray_hit(dist, i, dir))
    }

    /// What a ray meets as cover: as `bullet_hit_in`, leaving out door leaves and glass, which
    /// open and break, so they are never cover
    pub fn cover_hit_in(&self, origin: V3, dir: V3, max_dist: f32, rooms: &[u32]) -> Option<RayHit> {
        let counts = |i: usize, t: &Tri| !self.glass_tris.contains(&i) && !self.door_tris.contains(&i)
            && t.ray && !t.off && self.among(t, rooms);
        self.nearest_where(origin, dir, max_dist, BULLETS | SHOT, counts).map(|(dist, i)| self.ray_hit(dist, i, dir))
    }

    /// As `shot_hit`, for whether something is seen along the line rather than hit
    pub fn look_hit(&self, origin: V3, dir: V3, max_dist: f32) -> Option<RayHit> {
        let counts = |i: usize, t: &Tri| !self.glass_tris.contains(&i) && self.stops_rays(t);
        self.nearest_where(origin, dir, max_dist, BULLETS | LOOK, counts).map(|(dist, i)| self.ray_hit(dist, i, dir))
    }

    /// Bot sight passes through glass and respects the room and surface rules for bullets.
    pub fn sight_hit_in(&self, origin: V3, dir: V3, max_dist: f32, rooms: &[u32]) -> Option<RayHit> {
        let counts = |i: usize, t: &Tri| !self.glass_tris.contains(&i) && t.ray && !t.off && self.among(t, rooms);
        self.nearest_where(origin, dir, max_dist, BULLETS | LOOK, counts).map(|(dist, i)| self.ray_hit(dist, i, dir))
    }

    fn hit(&self, origin: V3, dir: V3, max_dist: f32, through: u8) -> Option<RayHit> {
        self.nearest(origin, dir, max_dist, through, false).map(|(dist, i)| self.ray_hit(dist, i, dir))
    }

    fn ray_hit(&self, dist: f32, i: usize, dir: V3) -> RayHit {
        let t = &self.tris[i];
        // The file's normals are not reliable about which side is front
        let n = if dot(t.n, dir) > 0.0 { scale(t.n, -1.0) } else { t.n };
        let door = self.door_of(i);
        let pane = if self.glass_tris.contains(&i) { self.groups.iter().position(|(_, r)| r.contains(&i)) } else { None };
        let object = self.blast_kind.get(i).is_some_and(|&k| k != LEVEL_FACE);
        RayHit { dist, normal: n, material: (t.material != usize::MAX).then_some(t.material), room: (t.room != NO_ROOM).then_some(t.room), door, pane, object, thing: self.thing_of(i) }
    }

    /// Whether door `index`'s leaf stops rays: as its 3D collision type says, or not at all while
    /// a bullet that went through it flies on (the bullet must not strike the same leaf again)
    pub fn set_door_ray(&mut self, index: usize, on: bool) {
        let Some(body) = self.doors.get(index) else { return };
        let ray = on && body.door.ray_body != crate::door::RayBody::None;
        for t in &mut self.tris[body.range.clone()] {
            t.ray = ray;
        }
    }

    pub fn triangle_count(&self) -> usize { self.tris.len() }

    /// Stop a named group of triangles (a glass pane) from blocking anything
    pub fn switch_off(&mut self, name: &str) {
        for (n, range) in &self.groups {
            if n == name {
                for t in &mut self.tris[range.clone()] {
                    t.off = true;
                }
            }
        }
    }

    /// Make what `switch_off` took away solid again
    pub fn switch_on(&mut self, name: &str) {
        for (n, range) in &self.groups {
            if n == name {
                for t in &mut self.tris[range.clone()] {
                    t.off = false;
                }
            }
        }
    }

    fn col(&self, x: f32) -> usize {
        (((x - self.min_x) / self.cell).floor().max(0.0) as usize).min(self.cols - 1)
    }

    fn row(&self, z: f32) -> usize {
        (((z - self.min_z) / self.cell).floor().max(0.0) as usize).min(self.rows - 1)
    }

    /// Sorts floors and walls by the original's slope rule, or not (see `original_slopes`)
    pub fn set_original_slopes(&mut self, on: bool) {
        self.original_slopes = on;
    }

    /// Puts everyone's eyes at the original's heights (`Params::step_eye`), or at those of recordings before the rule.
    /// The walking grids and cover maps are made with the heights as they are then, so a game sets it first.
    pub fn set_eye_heights(&mut self, on: bool) {
        let old = Params::default();
        self.params.eye_heights = on;
        (self.params.eye_height, self.params.crouch_eye_height) = if on { (STAND_EYE, CROUCH_EYE) } else { (old.eye_height, old.crouch_eye_height) };
    }

    /// Whether floors and walls are sorted by the original's slope rule
    pub fn original_slopes(&self) -> bool {
        self.original_slopes
    }

    /// Whether face `i` (`t`) is a floor, which holds a body up, by the slope rule in force
    fn floor_face(&self, i: usize, t: &Tri) -> bool {
        if self.original_slopes {
            t.n[1] >= FLOOR_NORMAL_Y || (self.any_slope.get(i).copied().unwrap_or(false) && t.n[1].abs() >= ANY_SLOPE_LEAST_NY)
        } else {
            t.n[1] >= self.walkable
        }
    }

    /// Whether face `i` (`t`) is steep enough to be a wall, which stops a body from the side (if
    /// it is one of the walls at all: `stops_body`), by the slope rule in force
    fn wall_face(&self, i: usize, t: &Tri) -> bool {
        if self.original_slopes {
            !self.floor_face(i, t) && t.n[1].abs() < WALL_NORMAL_Y
        } else {
            t.n[1].abs() < self.walkable
        }
    }

    /// Height of the highest walkable surface at (x, z) that is at or below
    /// `max_y`.
    pub fn ground_at(&self, x: f32, z: f32, max_y: f32) -> Option<f32> {
        if x < self.min_x - self.cell || z < self.min_z - self.cell {
            return None;
        }
        let mut best: Option<f32> = None;
        for &ti in &self.cells[self.row(z) * self.cols + self.col(x)] {
            let t = &self.tris[ti as usize];
            // Floors hold whichever room they belong to. Rooms overlap in walls and
            // ceilings, where a stray surface traps or blocks the player, but a floor under
            // the feet is never in the way, and a big hall is often several rooms with no
            // portal between them, so the room next door has to be walkable before the
            // player is deep inside it. With the floor list on, a room's own faces are floors
            // only where the level lists them (`set_listed_floors`).
            if t.off || !self.floor_face(ti as usize, t) || !self.listed_floor(ti as usize) || (self.floors_follow_rooms && t.hidden) {
                continue;
            }
            if let Some(y) = height_on_triangle(t, x, z) {
                if y <= max_y && best.map_or(true, |b| y > b) {
                    best = Some(y);
                }
            }
        }
        best
    }

    /// Advance the player by a desired horizontal displacement `(dx, dz)` over
    /// `dt` seconds: walls first (sliding), then gravity and ground snapping.
    /// The door whose leaf a body with its feet at `feet`, moving by `d` across the floor, has run into: a leaf its side
    /// touches with the move going at it. The nearest, when it touches more than one
    pub fn leaf_met(&self, feet: V3, d: [f32; 2]) -> Option<usize> {
        self.met(feet, d, self.doors.iter().map(|body| (body.bounds, body.range.clone())))
    }

    /// The whole pane of glass such a body has run into, as `leaf_met`: its index as the level lists them (`glass::panes`)
    pub fn pane_met(&self, feet: V3, d: [f32; 2]) -> Option<usize> {
        self.met(feet, d, self.pane_bounds.iter().copied().zip(self.groups.iter().map(|(_, range)| range.clone())))
    }

    /// Which of `things` (its bounds and its faces) a body at `feet` that moves by `d` touches, with the move going at it
    fn met(&self, feet: V3, d: [f32; 2], things: impl Iterator<Item = ([f32; 6], std::ops::Range<usize>)>) -> Option<usize> {
        /// How far off a face still counts as touched: the mover leaves a body a hair short of what stops it
        const TOUCH: f32 = 1.0;
        let reach = self.params.radius + TOUCH;
        let (low, high) = (feet[1] + self.params.step_up, feet[1] + self.params.height);
        let mut met: Option<(f32, usize)> = None;
        for (k, (b, range)) in things.enumerate() {
            if feet[0] < b[0] - reach || feet[0] > b[3] + reach || feet[2] < b[2] - reach || feet[2] > b[5] + reach || high < b[1] || low > b[4] {
                continue;
            }
            for t in self.tris[range].iter().filter(|t| !t.off) {
                let at = closest_on_triangle([feet[0], (low + high) * 0.5, feet[2]], t);
                let off = [at[0] - feet[0], at[2] - feet[2]];
                let far = off[0].hypot(off[1]);
                if at[1] >= low && at[1] <= high && far <= reach && off[0] * d[0] + off[1] * d[1] > 0.0 && met.is_none_or(|(m, _)| far < m) {
                    met = Some((far, k));
                }
            }
        }
        met.map(|(_, k)| k)
    }

    pub fn step(&self, p: &mut Player, d: [f32; 2], dt: f32) -> Option<usize> {
        self.step_body(p, d, dt, self.params.radius)
    }

    /// As `step`, for a body `radius` across the floor from its middle
    pub fn step_body(&self, p: &mut Player, d: [f32; 2], dt: f32, radius: f32) -> Option<usize> {
        // Substep so fast movement cannot jump through a wall
        let dist = (d[0] * d[0] + d[1] * d[1]).sqrt();
        let max_sub = radius * 0.5;
        let n = ((dist / max_sub).ceil() as usize).max(1);
        let mut touched = None;
        for _ in 0..n {
            let before = p.pos;
            p.pos[0] += d[0] / n as f32;
            p.pos[2] += d[1] / n as f32;
            self.push_out_of_walls(p, radius);
            // No floor anywhere below: the edge of the level, or a slit under its terrain (rm10's
            // room 37), where a body would fall for ever. It stops there as at a wall, on its
            // feet or in the air.
            if self.bottomless(p.pos) && !self.bottomless(before) {
                p.pos = before;
                continue;
            }
            self.settle_vertical(p, dt / n as f32);
            // Stepping up moves the body spheres, which can reveal new contacts
            self.push_out_of_walls(p, radius);
            touched = self.keep_out(before, p, radius).or(touched);
        }
        touched
    }

    /// The body walking from `from`, against the vehicles' boxes: a side its step ends nearer than its radius to, beside
    /// that side and from in front of it, puts it just past its radius from the side, so that it slides along. A place the
    /// walls then push it from, or one still against a box, leaves it where it was. One inside a box is not held. The
    /// vehicle it touched, if any.
    fn keep_out(&self, from: V3, p: &mut Player, radius: f32) -> Option<usize> {
        let (end, touched) = self.against_blockers(from, p.pos, radius);
        if touched.is_some() {
            let mut walled = Player { pos: end, ..p.clone() };
            self.push_out_of_walls(&mut walled, radius);
            let pushed = (walled.pos[0] - end[0]).hypot(walled.pos[2] - end[2]) > touched.map_or(0.0, |k| self.blockers[k].gap);
            p.pos = if pushed || self.against_blockers(from, end, radius).1.is_some() { from } else { end };
        }
        if !self.things.is_empty() {
            let height = self.params.body_height(p.crouched);
            let (end, met) = self.off_objects(p.pos, radius, height);
            if met {
                // Refused where the walls or another object will not have him there
                let mut walled = Player { pos: end, ..p.clone() };
                self.push_out_of_walls(&mut walled, radius);
                let pushed = (walled.pos[0] - end[0]).hypot(walled.pos[2] - end[2]) > OBJECT_GAP;
                p.pos = if pushed || self.off_objects(end, radius, height).1 { from } else { end };
            }
        }
        touched
    }

    /// Where the sides of the boxes put a body whose step goes from `from` to `to`, and the last box touched
    fn against_blockers(&self, from: V3, to: V3, radius: f32) -> (V3, Option<usize>) {
        let (mut at, mut touched) = (to, None);
        for (k, b) in self.blockers.iter().enumerate() {
            if b.at[1] + b.height < to[1] || b.at[1] + b.bottom > to[1] + b.man_height {
                continue;
            }
            let was = crate::vehicle::to_local(b.at, b.yaw, from);
            let mut is = crate::vehicle::to_local(b.at, b.yaw, at);
            let f = &b.footprint;
            let mut met = false;
            // Across and along: the box's two axes of the floor, and the footprint's matching ones
            for (axis, side, other) in [(0, 0, 2), (2, 1, 0)] {
                for (edge, out) in [(f.min[side], -1.0), (f.max[side], 1.0)] {
                    let beside = (f.min[1 - side]..=f.max[1 - side]).contains(&is[other]);
                    if beside && ((is[axis] - edge) * out).abs() < radius && (was[axis] - edge) * out >= 0.0 {
                        is[axis] = edge + out * (radius + b.gap);
                        met = true;
                    }
                }
            }
            if met {
                let world = crate::vehicle::to_world(b.at, b.yaw, is);
                (at[0], at[2]) = (world[0], world[2]);
                touched = Some(k);
            }
        }
        (at, touched)
    }

    /// As `step_body`, the walls of the level's rooms being what `walls` makes of a substep from one place to another (where
    /// it ends) and not the rooms' faces: of the faces only the doors' and the objects' push the body
    pub fn step_body_walled(&self, p: &mut Player, d: [f32; 2], dt: f32, radius: f32, walls: impl Fn(V3, V3) -> V3) -> Option<usize> {
        let n = (((d[0] * d[0] + d[1] * d[1]).sqrt() / (radius * 0.5)).ceil() as usize).max(1);
        let mut touched = None;
        for _ in 0..n {
            let before = p.pos;
            p.pos[0] += d[0] / n as f32;
            p.pos[2] += d[1] / n as f32;
            self.push_out_by(p, radius, true);
            p.pos = walls(before, p.pos);
            if self.bottomless(p.pos) && !self.bottomless(before) {
                p.pos = before;
                continue;
            }
            self.settle_vertical(p, dt / n as f32);
            touched = self.keep_out(before, p, radius).or(touched);
        }
        touched
    }

    /// As `step_body`, with the floor found by `floor` and not among the faces: given what it carries (`state`), where the
    /// body was and where a substep's walls put it, the floor there and what it then carries, or None where it has none. A
    /// substep with no floor, or to a floor a step or more above where it was, is refused: the body stays where it was. A
    /// floor found takes the body's feet to it.
    pub fn step_body_floored<S: Copy>(&self, p: &mut Player, d: [f32; 2], radius: f32, state: &mut S, floor: impl Fn(S, V3, V3) -> Option<(S, f32)>) -> Option<usize> {
        let dist = (d[0] * d[0] + d[1] * d[1]).sqrt();
        let n = ((dist / (radius * 0.5)).ceil() as usize).max(1);
        let mut touched = None;
        for _ in 0..n {
            let before = p.pos;
            p.pos[0] += d[0] / n as f32;
            p.pos[2] += d[1] / n as f32;
            self.push_out_of_walls(p, radius);
            match floor(*state, before, p.pos) {
                Some((next, y)) if y < before[1] + self.params.step_up => {
                    *state = next;
                    p.pos[1] = y;
                    p.vel_y = 0.0;
                    p.on_ground = true;
                    self.push_out_of_walls(p, radius);
                    touched = self.keep_out(before, p, radius).or(touched);
                }
                _ => p.pos = before,
            }
        }
        touched
    }

    /// The floor a man in a fall, or about to start one, has at `(x, z)` with his feet at `feet` where the level has
    /// no graph of its own: the highest that is no more than `FALL_PROBE` over them. None where there is none, or it is
    /// `FALL_REFUSE` or more over them: there the move is refused. Walking has its own rule.
    pub fn fall_floor(&self, x: f32, z: f32, feet: f32) -> Option<f32> {
        self.ground_at(x, z, feet + FALL_PROBE).filter(|&floor| floor < feet + FALL_REFUSE)
    }

    /// The highest face at (x, z), no higher than `max_y`, of an object that can carry a man
    pub fn carried_floor(&self, x: f32, z: f32, max_y: f32) -> Option<f32> {
        if x < self.min_x - self.cell || z < self.min_z - self.cell {
            return None;
        }
        self.cells[self.row(z) * self.cols + self.col(x)].iter().map(|&ti| ti as usize)
            .filter(|&ti| self.carried.get(ti).copied().unwrap_or(false) && !self.tris[ti].off && self.floor_face(ti, &self.tris[ti]))
            .filter_map(|ti| height_on_triangle(&self.tris[ti], x, z))
            .filter(|&y| y <= max_y)
            .reduce(f32::max)
    }

    /// Whether there is no walkable floor at all below `feet` (within a step up), here or a
    /// hair to either side: a seam between two floors' triangles is not a drop
    fn bottomless(&self, feet: V3) -> bool {
        let top = feet[1] + self.params.step_up;
        [[0.0, 0.0], [HAIR, 0.0], [-HAIR, 0.0], [0.0, HAIR], [0.0, -HAIR]].iter()
            .all(|o| self.ground_at(feet[0] + o[0], feet[2] + o[1], top).is_none())
    }

    fn settle_vertical(&self, p: &mut Player, dt: f32) {
        let prm = &self.params;
        let ground = self.ground_at(p.pos[0], p.pos[2], p.pos[1] + prm.step_up);

        if p.on_ground {
            // A hair off the floor's edge, over the seam allowance, the body stays standing
            if ground.is_none() && self.edge_hold && !self.bottomless(p.pos) {
                p.vel_y = 0.0;
                return;
            }
            if let Some(g) = ground {
                // Walk up steps, or down them if the drop is small enough
                if p.pos[1] - g <= prm.step_down {
                    p.pos[1] = g;
                    p.vel_y = 0.0;
                    return;
                }
            }
            p.on_ground = false;
        }

        p.vel_y -= prm.gravity * dt;
        p.pos[1] += p.vel_y * dt;
        if let Some(g) = ground {
            if p.pos[1] <= g {
                p.pos[1] = g;
                p.vel_y = 0.0;
                p.on_ground = true;
            }
        }
    }

    /// Where a climb from `p` toward `dir` (a unit step across the ground, as `step` takes it)
    /// would put the feet, if there is a ledge to go up onto.
    ///
    /// The ledge is a walkable floor a body's reach ahead (one radius and a half) that is
    /// above the step-up and no higher than `climb_max`. The body goes up the face, then over to
    /// stand a radius in from the edge; that has to be clear of walls and of a ceiling too low
    /// to stand under, with the body raised where it is, halfway, and at the end.
    pub fn climb_target(&self, p: &Player, dir: [f32; 2]) -> Option<V3> {
        let prm = &self.params;
        let norm = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt();
        if !p.on_ground || norm < 1e-4 || (p.crouched && !self.room_to_stand(p)) {
            return None;
        }
        let (ux, uz) = (dir[0] / norm, dir[1] / norm);
        let ledge_at = |d: f32| {
            let (x, z) = (p.pos[0] + ux * d, p.pos[2] + uz * d);
            self.ground_at(x, z, p.pos[1] + prm.climb_max).filter(|&g| g - p.pos[1] >= prm.step_up).map(|g| [x, g, z])
        };
        // The edge: the nearest point ahead where a floor above the step-up begins
        let mut d = 5.0;
        let edge = loop {
            if d > prm.radius * 1.5 {
                return None;
            }
            if let Some(at) = ledge_at(d) {
                break (d, at[1]);
            }
            d += 5.0;
        };
        let (edge_d, top) = edge;
        let fits = |at: V3| {
            let stand = Player { pos: at, vel_y: 0.0, on_ground: true, crouched: false };
            self.wall_clearance(&stand) >= -0.5 && self.room_to_stand(&Player { crouched: true, ..stand })
        };
        // Raised where it stands: nothing across the way up
        if !fits([p.pos[0], top, p.pos[2]]) {
            return None;
        }
        [prm.radius, prm.radius * 0.5, 3.0].into_iter().find_map(|inward| {
            let at = ledge_at(edge_d + inward).filter(|at| (at[1] - top).abs() < prm.step_up * 0.5)?;
            let half = [(p.pos[0] + at[0]) * 0.5, top, (p.pos[2] + at[2]) * 0.5];
            (fits(at) && fits(half)).then_some(at)
        })
    }

    /// The original's ledge finder: the floor two radii ahead of `feet` along the unit step
    /// `facing`, looked for from 175 above the feet downward (the highest floor below that), and
    /// how high it is over the feet. A floor counts from a step (61) up to under 175 over the
    /// feet, and only when a body of `radius` and the body's height can sweep from over the feet to
    /// over that floor at the floor's height without a wall in the way (`mover_push` at four
    /// points along the line). Any floor will do: it need not be a wall's top. Returns the floor's
    /// height and `h`.
    ///
    /// `drop` is how far below the feet the height is measured from (`ledge::DROP`, or 0 for a
    /// recording before version 58): the probe starts 175 over that point, and `h` is the floor's
    /// height over it.
    pub fn ledge_ahead(&self, feet: V3, facing: [f32; 2], radius: f32, drop: f32) -> Option<(f32, f32)> {
        let norm = facing[0].hypot(facing[1]);
        if norm < 1e-4 {
            return None;
        }
        let (ux, uz) = (facing[0] / norm, facing[1] / norm);
        let (x, z) = (feet[0] + ux * 2.0 * radius, feet[2] + uz * 2.0 * radius);
        let base = feet[1] - drop;
        let floor = self.ground_at(x, z, base + crate::ledge::MOST)?;
        let h = floor - base;
        if !(crate::ledge::LEAST..crate::ledge::MOST).contains(&h) {
            return None;
        }
        let from = [feet[0], floor, feet[2]];
        let clear = (1..=4).all(|k| {
            let t = k as f32 / 4.0;
            self.mover_push(from, [feet[0] + (x - feet[0]) * t, floor, feet[2] + (z - feet[2]) * t], radius, self.params.height).is_none()
        });
        clear.then_some((floor, h))
    }

    /// A body in the air, `radius` across, goes `d` across, kept out of the walls in short substeps
    pub fn move_air(&self, p: &mut Player, d: [f32; 2], radius: f32) {
        let n = (((d[0] * d[0] + d[1] * d[1]).sqrt() / (radius * 0.5)).ceil() as usize).max(1);
        for _ in 0..n {
            p.pos[0] += d[0] / n as f32;
            p.pos[2] += d[1] / n as f32;
            self.push_out_of_walls(p, radius);
        }
    }

    /// Move a body across the floor by `d` with the walls' say only: its feet stay at their
    /// height, and its sides are pushed out of the walls as `step_body` does, in the same short
    /// substeps. For a climb, which sets the height itself.
    pub fn move_flat(&self, p: &mut Player, d: [f32; 2]) {
        let radius = self.params.radius;
        let n = (((d[0] * d[0] + d[1] * d[1]).sqrt() / (radius * 0.5)).ceil() as usize).max(1);
        for _ in 0..n {
            p.pos[0] += d[0] / n as f32;
            p.pos[2] += d[1] / n as f32;
            self.push_out_of_walls(p, radius);
        }
    }

    /// As `move_flat`, the walls of the level being what `walls` makes of a substep from one place to another (where it
    /// ends): of the faces only the doors' and the objects' push the body from either side
    pub fn move_flat_walled(&self, p: &mut Player, d: [f32; 2], walls: impl Fn(V3, V3) -> V3) {
        let radius = self.params.radius;
        let n = (((d[0] * d[0] + d[1] * d[1]).sqrt() / (radius * 0.5)).ceil() as usize).max(1);
        for _ in 0..n {
            let before = p.pos;
            p.pos[0] += d[0] / n as f32;
            p.pos[2] += d[1] / n as f32;
            self.push_out_by(p, radius, true);
            p.pos = walls(before, p.pos);
        }
    }

    /// Makes every face past the floor's one of an object of the map that cannot be destroyed
    #[cfg(test)]
    pub(crate) fn boxes_are_objects(&mut self) {
        self.blast_kind = (0..self.tris.len()).map(|i| if i < 2 { LEVEL_FACE } else { OBJECT_FACE }).collect();
    }

    /// A thin wall across x at `z`, from the ground to `height`, for trying out what a body
    /// does at an edge. Its face looks toward -z.
    #[cfg(test)]
    pub(crate) fn add_wall(&mut self, z: f32, height: f32, half: f32) {
        let tri = |a, b, c| Tri { a, b, c, n: [0.0, 0.0, -1.0], off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 };
        let (a, b, c, d) = ([-half, 0.0, z], [half, 0.0, z], [half, height, z], [-half, height, z]);
        self.add_test_tris(vec![tri(a, b, c), tri(a, c, d)]);
    }

    /// A wall across x at `z` from `x0` to `x1` only, so that a test's doorway can have walls beside it
    #[cfg(test)]
    pub(crate) fn add_wall_span(&mut self, z: f32, x0: f32, x1: f32, height: f32) {
        let tri = |a, b, c| Tri { a, b, c, n: [0.0, 0.0, -1.0], off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 };
        let (a, b, c, d) = ([x0, 0.0, z], [x1, 0.0, z], [x1, height, z], [x0, height, z]);
        self.add_test_tris(vec![tri(a, b, c), tri(a, c, d)]);
    }

    /// `add_ledge` turned a quarter: the face at `x`, the top from there `depth` on toward +x, between `z0` and `z1`
    #[cfg(test)]
    pub(crate) fn add_ledge_across_z(&mut self, x: f32, height: f32, depth: f32, z0: f32, z1: f32) {
        let tri = |a, b, c, n| Tri { a, b, c, n, off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 };
        let (a, b, c, d) = ([x, 0.0, z0], [x, 0.0, z1], [x, height, z1], [x, height, z0]);
        let (e, f) = ([x + depth, height, z1], [x + depth, height, z0]);
        let (side, up) = ([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        self.add_test_tris(vec![tri(a, b, c, side), tri(a, c, d, side), tri(d, c, e, up), tri(d, e, f, up)]);
    }

    /// A thin wall across x at `z` from `bottom` to `top`, a face of room 0, looking toward `nz` along z: a guard wall
    /// over the edge of a ledge
    #[cfg(test)]
    pub(crate) fn add_guard(&mut self, z: f32, bottom: f32, top: f32, half: f32, nz: f32) {
        let tri = |a, b, c| Tri { a, b, c, n: [0.0, 0.0, nz], off: false, ajar: false, hidden: false, material: usize::MAX, room: 0, wall: true, ray: true, passes: 0 };
        let (a, b, c, d) = ([-half, bottom, z], [half, bottom, z], [half, top, z], [-half, top, z]);
        self.add_test_tris(vec![tri(a, b, c), tri(a, c, d)]);
    }

    /// A wall like `add_wall`'s, a face of `room`: it stops only where that room is solid
    #[cfg(test)]
    pub(crate) fn add_room_wall(&mut self, room: u32, z: f32, height: f32, half: f32) {
        let tri = |a, b, c| Tri { a, b, c, n: [0.0, 0.0, -1.0], off: false, ajar: false, hidden: false, material: usize::MAX, room, wall: true, ray: true, passes: 0 };
        let (a, b, c, d) = ([-half, 0.0, z], [half, 0.0, z], [half, height, z], [-half, height, z]);
        self.add_test_tris(vec![tri(a, b, c), tri(a, c, d)]);
    }

    /// A floor at height `y` over x from -500 to 500 and z from `z0` to `z1`, a face of `room`
    #[cfg(test)]
    pub(crate) fn add_room_floor(&mut self, room: u32, y: f32, z0: f32, z1: f32) {
        let tri = |a, b, c| Tri { a, b, c, n: [0.0, 1.0, 0.0], off: false, ajar: false, hidden: false, material: usize::MAX, room, wall: true, ray: true, passes: 0 };
        let (a, b, c, d) = ([-500.0, y, z0], [500.0, y, z0], [500.0, y, z1], [-500.0, y, z1]);
        self.add_test_tris(vec![tri(a, c, b), tri(a, d, c)]);
    }

    /// `add_room_floor`'s, as the top of an object that can carry a man
    #[cfg(test)]
    pub(crate) fn add_carried_floor(&mut self, y: f32, z0: f32, z1: f32) {
        self.add_room_floor(NO_ROOM, y, z0, z1);
        self.carried.resize(self.tris.len() - 2, false);
        self.carried.resize(self.tris.len(), true);
    }

    /// A floor that rises toward +z from the ground at `z0` to `height` at `z1`, over x from `-half` to `half`
    #[cfg(test)]
    pub(crate) fn add_ramp(&mut self, z0: f32, z1: f32, height: f32, half: f32) {
        let l = height.hypot(z1 - z0);
        let n = [0.0, (z1 - z0) / l, -height / l];
        let tri = |a, b, c| Tri { a, b, c, n, off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 };
        let (a, b, c, d) = ([-half, 0.0, z0], [half, 0.0, z0], [half, height, z1], [-half, height, z1]);
        self.add_test_tris(vec![tri(a, c, b), tri(a, d, c)]);
    }

    /// A ledge: the wall of `add_wall` with a floor on top of it, `depth` units deep.
    #[cfg(test)]
    pub(crate) fn add_ledge(&mut self, z: f32, height: f32, half: f32, depth: f32) {
        self.add_wall(z, height, half);
        let tri = |a, b, c| Tri { a, b, c, n: [0.0, 1.0, 0.0], off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 };
        let (a, b, c, d) = ([-half, height, z], [half, height, z], [half, height, z + depth], [-half, height, z + depth]);
        self.add_test_tris(vec![tri(a, c, b), tri(a, d, c)]);
    }

    #[cfg(test)]
    fn add_test_tris(&mut self, tris: Vec<Tri>) {
        for t in tris {
            let i = self.tris.len() as u32;
            let lo = |k: usize| t.a[k].min(t.b[k]).min(t.c[k]);
            let hi = |k: usize| t.a[k].max(t.b[k]).max(t.c[k]);
            for r in self.row(lo(2))..=self.row(hi(2)) {
                for c in self.col(lo(0))..=self.col(hi(0)) {
                    self.cells[r * self.cols + c].push(i);
                }
            }
            if self.boxes.len() == self.tris.len() {
                self.boxes.push(t.lies_in());
            }
            self.tris.push(t);
        }
    }

    /// Whether a crouched player has the room to stand up: nothing solid between the top of
    /// the crouched body and the top of a standing one
    pub fn room_to_stand(&self, p: &Player) -> bool {
        let prm = &self.params;
        // A square within the body's circle, from the crouched head to the standing one
        let half = prm.radius * 0.7;
        let b = [p.pos[0] - half, p.pos[1] + prm.crouch_height, p.pos[2] - half, p.pos[0] + half, p.pos[1] + prm.height, p.pos[2] + half];
        for r in self.row(b[2])..=self.row(b[5]) {
            for c in self.col(b[0])..=self.col(b[3]) {
                for &ti in &self.cells[r * self.cols + c] {
                    let t = &self.tris[ti as usize];
                    if self.stops_body(t) && reaches_into(t, &b) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Depenetrate the body (a stack of spheres) from wall-like triangles,
    /// moving only horizontally.
    fn push_out_of_walls(&self, p: &mut Player, radius: f32) {
        self.push_out_by(p, radius, false)
    }

    /// `push_out_of_walls`; with `objects_only` the faces of the level's rooms push nobody
    fn push_out_by(&self, p: &mut Player, radius: f32, objects_only: bool) {
        let prm = &self.params;
        // Spheres start above step height so ledges the player can climb are
        // not treated as walls
        let lo = prm.step_up + radius;
        let hi = (prm.body_height(p.crouched) - radius).max(lo);
        let count = 3;

        let mut near: Vec<u32> = Vec::new();
        for _ in 0..8 {
            near.clear();
            let reach = radius;
            let (c0, c1) = (self.col(p.pos[0] - reach), self.col(p.pos[0] + reach));
            let (r0, r1) = (self.row(p.pos[2] - reach), self.row(p.pos[2] + reach));
            for r in r0..=r1 {
                for c in c0..=c1 {
                    near.extend_from_slice(&self.cells[r * self.cols + c]);
                }
            }
            near.sort_unstable();
            near.dedup();

            let mut moved = false;
            for k in 0..count {
                let h = lo + (hi - lo) * (k as f32 / (count - 1) as f32);
                for &ti in &near {
                    let t = &self.tris[ti as usize];
                    if (objects_only && t.room != NO_ROOM) || !self.stops_body(t) || !self.wall_face(ti as usize, t) || self.way_only.contains(&(ti as usize)) {
                        continue;
                    }
                    // Recomputed per triangle: earlier pushes move the body
                    let center = [p.pos[0], p.pos[1] + h, p.pos[2]];
                    let q = closest_on_triangle(center, t);
                    let away = sub(center, q);
                    let dist = len(away);
                    if dist >= radius {
                        continue;
                    }
                    // Horizontal push away from the contact
                    let (mut hx, mut hz) = (away[0], away[2]);
                    let mut hl = (hx * hx + hz * hz).sqrt();
                    if hl < 1e-4 {
                        // Center is on the triangle; use its normal
                        hx = t.n[0];
                        hz = t.n[2];
                        hl = (hx * hx + hz * hz).sqrt();
                        if hl < 1e-4 {
                            continue;
                        }
                    }
                    let depth = radius - dist;
                    p.pos[0] += hx / hl * depth;
                    p.pos[2] += hz / hl * depth;
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
    }

    /// Returns unique room IDs containing walkable floor triangles.
    pub fn rooms_with_floors(&self) -> Vec<u32> {
        let mut rooms: Vec<u32> = self.tris.iter().enumerate().filter(|&(i, t)| t.room != NO_ROOM && self.floor_face(i, t) && self.listed_floor(i)).map(|(_, t)| t.room).collect();
        rooms.sort();
        rooms.dedup();
        rooms
    }

    /// The extent of a room's floors across the ground: min x, min z, max x, max z
    pub fn floor_bounds(&self, room: u32) -> Option<[f32; 4]> {
        self.tris.iter().enumerate().filter(|&(i, t)| t.room == room && self.floor_face(i, t) && self.listed_floor(i)).flat_map(|(_, t)| [t.a, t.b, t.c]).fold(None, |b, p| {
            let [x0, z0, x1, z1] = b.unwrap_or([p[0], p[2], p[0], p[2]]);
            Some([x0.min(p[0]), z0.min(p[2]), x1.max(p[0]), z1.max(p[2])])
        })
    }

    /// The heights of a room's floors at (x, z), whatever rooms are solid around the players
    pub fn floors_in(&self, room: u32, x: f32, z: f32) -> Vec<f32> {
        let mut ys: Vec<f32> = self.cells[self.row(z) * self.cols + self.col(x)].iter()
            .map(|&ti| (ti as usize, &self.tris[ti as usize]))
            .filter(|&(i, t)| t.room == room && !t.off && self.floor_face(i, t) && self.listed_floor(i))
            .filter_map(|(_, t)| height_on_triangle(t, x, z))
            .collect();
        ys.sort_by(f32::total_cmp);
        ys.dedup_by(|a, b| (*a - *b).abs() < 1.0);
        ys
    }

    /// Every floor face's room and box across the floor (least x and z, then most), for a survey of where the
    /// level has floor at all
    pub fn floor_spans(&self) -> impl Iterator<Item = (u32, [f32; 4])> + '_ {
        self.tris.iter().enumerate().filter(|&(i, t)| !t.off && self.floor_face(i, t) && self.listed_floor(i)).map(|(_, t)| {
            let lo = |k: usize| t.a[k].min(t.b[k]).min(t.c[k]);
            let hi = |k: usize| t.a[k].max(t.b[k]).max(t.c[k]);
            (t.room, [lo(0), lo(2), hi(0), hi(2)])
        })
    }

    /// As `wall_clearance`, but among the walls of one room only (and those of no room), and
    /// not its doors, which open and close: whether a body could stand there in that room
    pub fn wall_clearance_in(&self, p: &Player, room: u32) -> f32 {
        self.clearance_in(p, room, true)
    }

    /// Clearance for the static walking graph. Pane state is checked when a route is queried.
    pub fn structural_clearance_in(&self, p: &Player, room: u32) -> f32 {
        self.clearance_in(p, room, false)
    }

    fn clearance_in(&self, p: &Player, room: u32, glass: bool) -> f32 {
        self.clearance_by(p, room, glass, true)
    }

    /// `structural_clearance_in` measuring every face (for a test to hold the other to)
    #[cfg(test)]
    pub fn structural_clearance_in_every_face(&self, p: &Player, room: u32) -> f32 {
        self.clearance_by(p, room, false, false)
    }

    /// `clearance_in`, leaving out the faces that cannot come nearer than the nearest found so far (`prune`), or
    /// measuring every one
    fn clearance_by(&self, p: &Player, room: u32, glass: bool, prune: bool) -> f32 {
        let prm = &self.params;
        let lo = prm.step_up + prm.radius;
        let hi = (prm.body_height(p.crouched) - prm.radius).max(lo);
        let reach = prm.radius * 2.0;
        let (c0, c1) = (self.col(p.pos[0] - reach), self.col(p.pos[0] + reach));
        let (r0, r1) = (self.row(p.pos[2] - reach), self.row(p.pos[2] + reach));
        let mut worst = f32::INFINITY;
        // The three centres lie on one upright line: a face whose box is farther from that line than the nearest found
        // (by more than any rounding) has none of them nearer
        let (low, high) = (p.pos[1] + lo, p.pos[1] + lo + (hi - lo));
        for r in r0..=r1 {
            for c in c0..=c1 {
                for &ti in &self.cells[r * self.cols + c] {
                    let t = &self.tris[ti as usize];
                    if !t.wall || t.off || (!self.every_room && t.room != room && t.room != NO_ROOM) || self.door_tris.contains(&(ti as usize)) || (!glass && self.glass_tris.contains(&(ti as usize))) || !self.wall_face(ti as usize, t) {
                        continue;
                    }
                    if prune && worst.is_finite() {
                        let gap = |at: f32, from: f32, to: f32| (from - at).max(at - to).max(0.0);
                        let (dx, dz) = (gap(p.pos[0], t.a[0].min(t.b[0]).min(t.c[0]), t.a[0].max(t.b[0]).max(t.c[0])), gap(p.pos[2], t.a[2].min(t.b[2]).min(t.c[2]), t.a[2].max(t.b[2]).max(t.c[2])));
                        let dy = (t.a[1].min(t.b[1]).min(t.c[1]) - high).max(low - t.a[1].max(t.b[1]).max(t.c[1])).max(0.0);
                        if (dx * dx + dy * dy + dz * dz).sqrt() - prm.radius > worst + CLEARANCE_MARGIN {
                            continue;
                        }
                    }
                    for k in 0..3 {
                        let center = [p.pos[0], p.pos[1] + lo + (hi - lo) * (k as f32 / 2.0), p.pos[2]];
                        #[cfg(test)]
                        CLOSEST_TESTS.with(|n| n.set(n.get() + 1));
                        worst = worst.min(len(sub(center, closest_on_triangle(center, t))) - prm.radius);
                    }
                }
            }
        }
        worst
    }

    /// The original's walking test for a move of a person from `from` to `to` (feet): each wall
    /// the end point comes within `radius` of, across the floor, pushes it out to the radius and a
    /// half unit more on the side the wall faces, one wall after another. A wall counts only from
    /// the side it faces, with the start on that side, where the end point lies along it, and
    /// where it rises more than a step (61) over the feet and starts below `height` over them.
    /// Only the end point is tested, not the way there. After a push the walls are looked at once
    /// more: if the pushed point is still within reach of one, it goes back to `from`. None when
    /// no wall touches the end point; else where it ends.
    pub fn mover_push(&self, from: V3, to: V3, radius: f32, height: f32) -> Option<V3> {
        let step = self.params.step_up;
        // The wall as a line across the floor: a point on it, its normal and its run along it
        let strip = |i: usize| -> Option<([f32; 2], [f32; 2], f32, f32, f32, f32)> {
            let t = &self.tris[i];
            if !self.stops_body(t) || !self.wall_face(i, t) {
                return None;
            }
            let flat = t.n[0].hypot(t.n[2]);
            if flat < 1e-4 {
                return None;
            }
            let n = [t.n[0] / flat, t.n[2] / flat];
            let along = [-n[1], n[0]];
            let a = [t.a[0], t.a[2]];
            let s = |p: V3| (p[0] - a[0]) * along[0] + (p[2] - a[1]) * along[1];
            let (s0, s1) = [t.a, t.b, t.c].iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &p| (lo.min(s(p)), hi.max(s(p))));
            let (bottom, top) = (t.a[1].min(t.b[1]).min(t.c[1]), t.a[1].max(t.b[1]).max(t.c[1]));
            Some((a, n, s0, s1, bottom, top))
        };
        let near: Vec<u32> = {
            let reach = radius * 2.0;
            let mut v = Vec::new();
            for r in self.row(to[2] - reach)..=self.row(to[2] + reach) {
                for c in self.col(to[0] - reach)..=self.col(to[0] + reach) {
                    v.extend_from_slice(&self.cells[r * self.cols + c]);
                }
            }
            v.sort_unstable();
            v.dedup();
            v
        };
        // Whether the wall stops an end point `p`, and how far `p` is from its line
        let stops = |w: &([f32; 2], [f32; 2], f32, f32, f32, f32), p: V3| -> Option<f32> {
            let (a, n, s0, s1, bottom, top) = *w;
            if !(bottom < p[1] + height && top > p[1] + step) {
                return None;
            }
            let d = |q: V3| (q[0] - a[0]) * n[0] + (q[2] - a[1]) * n[1];
            let (dp, df) = (d(p), d(from));
            if !(dp > -radius && dp < radius) || df < 0.0 {
                return None;
            }
            // Along the wall, or within half the radius past an end and the radius of that end
            let s = (p[0] - a[0]) * -n[1] + (p[2] - a[1]) * n[0];
            let end = |e: f32| {
                let at = [a[0] + -n[1] * e, a[1] + n[0] * e];
                (p[0] - at[0]).hypot(p[2] - at[1]) < radius
            };
            let on = (s >= s0 && s <= s1) || (s < s0 && s0 - s <= radius / 2.0 && end(s0)) || (s > s1 && s - s1 <= radius / 2.0 && end(s1));
            on.then_some(dp)
        };
        let walls: Vec<_> = near.iter().filter_map(|&ti| strip(ti as usize)).collect();
        let mut end = to;
        let mut hit = false;
        for w in &walls {
            if let Some(d) = stops(w, end) {
                let push = radius - d + 0.5;
                end[0] += w.1[0] * push;
                end[2] += w.1[1] * push;
                hit = true;
            }
        }
        if !hit {
            return None;
        }
        if end != from && walls.iter().any(|w| stops(w, end).is_some()) {
            end = from;
        }
        Some(end)
    }

    /// Minimum clearance between the body's spheres and triangles that stop the body and are too
    /// steep to walk on. Negative values indicate penetration.
    pub fn wall_clearance(&self, p: &Player) -> f32 {
        let prm = &self.params;
        let lo = prm.step_up + prm.radius;
        let hi = (prm.body_height(p.crouched) - prm.radius).max(lo);
        let mut worst = f32::INFINITY;
        for k in 0..3 {
            let h = lo + (hi - lo) * (k as f32 / 2.0);
            let center = [p.pos[0], p.pos[1] + h, p.pos[2]];
            let reach = prm.radius * 2.0;
            let (c0, c1) = (self.col(p.pos[0] - reach), self.col(p.pos[0] + reach));
            let (r0, r1) = (self.row(p.pos[2] - reach), self.row(p.pos[2] + reach));
            for r in r0..=r1 {
                for c in c0..=c1 {
                    for &ti in &self.cells[r * self.cols + c] {
                        let t = &self.tris[ti as usize];
                        if !self.stops_body(t) || !self.wall_face(ti as usize, t) {
                            continue;
                        }
                        let d = len(sub(center, closest_on_triangle(center, t))) - prm.radius;
                        worst = worst.min(d);
                    }
                }
            }
        }
        worst
    }
}

/// Whether a triangle reaches into a box (min x, y, z, max x, y, z), by the separating axis
/// test: they are apart if some axis (the box's three, the triangle's normal, or an edge of
/// one crossed with an edge of the other) has them on either side of a gap
fn reaches_into(t: &Tri, b: &[f32; 6]) -> bool {
    let center = [(b[0] + b[3]) * 0.5, (b[1] + b[4]) * 0.5, (b[2] + b[5]) * 0.5];
    let half = [(b[3] - b[0]) * 0.5, (b[4] - b[1]) * 0.5, (b[5] - b[2]) * 0.5];
    let v = [sub(t.a, center), sub(t.b, center), sub(t.c, center)];
    let apart = |axis: V3| {
        if dot(axis, axis) < 1e-12 {
            return false;
        }
        let p = v.map(|c| dot(c, axis));
        let reach = (0..3).map(|i| half[i] * axis[i].abs()).sum::<f32>();
        p[0].min(p[1]).min(p[2]) >= reach || p[0].max(p[1]).max(p[2]) <= -reach
    };
    let units = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let edges = [sub(v[1], v[0]), sub(v[2], v[1]), sub(v[0], v[2])];
    if units.iter().any(|&u| apart(u)) || apart(cross(edges[0], edges[1])) {
        return false;
    }
    !units.iter().any(|&u| edges.iter().any(|&e| apart(cross(u, e))))
}

/// Y of triangle `t` at (x, z) if that point lies inside the triangle's XZ
/// projection.
fn height_on_triangle(t: &Tri, x: f32, z: f32) -> Option<f32> {
    let (ax, az) = (t.a[0], t.a[2]);
    let (v0x, v0z) = (t.b[0] - ax, t.b[2] - az);
    let (v1x, v1z) = (t.c[0] - ax, t.c[2] - az);
    let (v2x, v2z) = (x - ax, z - az);
    let den = v0x * v1z - v1x * v0z;
    if den.abs() < 1e-6 {
        return None;
    }
    let u = (v2x * v1z - v1x * v2z) / den;
    let v = (v0x * v2z - v2x * v0z) / den;
    const EPS: f32 = 1e-4;
    if u < -EPS || v < -EPS || u + v > 1.0 + EPS {
        return None;
    }
    Some(t.a[1] + u * (t.b[1] - t.a[1]) + v * (t.c[1] - t.a[1]))
}

/// Closest point on triangle `t` to `p` (Ericson, Real-Time Collision
/// Detection 5.1.5).
fn closest_on_triangle(p: V3, t: &Tri) -> V3 {
    let (a, b, c) = (t.a, t.b, t.c);
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return add(a, scale(ab, d1 / (d1 - d3)));
    }
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return add(a, scale(ac, d2 / (d2 - d6)));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return add(b, scale(sub(c, b), w));
    }
    let denom = 1.0 / (va + vb + vc);
    add(a, add(scale(ab, vb * denom), scale(ac, vc * denom)))
}

/// The distance from a triangle to the nearest of a body's sphere centers, with feet at `feet`.
fn body_distance(params: &Params, feet: V3, crouched: bool, t: &Tri) -> f32 {
    // Feet, then the lowest height, then the offset: the order the clearance checks always used.
    let (lo, hi) = params.sphere_range(crouched);
    (0..3)
        .map(|k| {
            let center = [feet[0], feet[1] + lo + (hi - lo) * k as f32 / 2.0, feet[2]];
            len(sub(center, closest_on_triangle(center, t)))
        })
        .fold(f32::INFINITY, f32::min)
}

/// As `body_distance`, for a standing body whose feet move straight from `from` to `to`.
fn swept_body_distance(params: &Params, from: V3, to: V3, t: &Tri) -> f32 {
    params.sphere_heights(false).iter()
        .map(|h| segment_triangle_distance([from[0], from[1] + h, from[2]], [to[0], to[1] + h, to[2]], t))
        .fold(f32::INFINITY, f32::min)
}

fn segment_triangle_distance(a: V3, b: V3, t: &Tri) -> f32 {
    let delta = sub(b, a);
    let length = len(delta);
    if length > 1e-6 && crate::combat::ray_triangle(a, scale(delta, 1.0 / length), t.a, t.b, t.c).is_some_and(|d| d <= length) {
        return 0.0;
    }
    let ends = len(sub(a, closest_on_triangle(a, t))).min(len(sub(b, closest_on_triangle(b, t))));
    [(t.a, t.b), (t.b, t.c), (t.c, t.a)].into_iter()
        .map(|(c, d)| segment_distance(a, b, c, d)).fold(ends, f32::min)
}

fn segment_distance(a: V3, b: V3, c: V3, d: V3) -> f32 {
    let (u, v, w) = (sub(b, a), sub(d, c), sub(a, c));
    let (uu, vv, uv, uw, vw) = (dot(u, u), dot(v, v), dot(u, v), dot(u, w), dot(v, w));
    let mut s = if uu <= 1e-6 {
        0.0
    } else if vv <= 1e-6 {
        (-uw / uu).clamp(0.0, 1.0)
    } else {
        let den = uu * vv - uv * uv;
        if den > 1e-6 { ((uv * vw - uw * vv) / den).clamp(0.0, 1.0) } else { 0.0 }
    };
    let mut t = if vv <= 1e-6 { 0.0 } else { (uv * s + vw) / vv };
    if t < 0.0 {
        t = 0.0;
        s = if uu <= 1e-6 { 0.0 } else { (-uw / uu).clamp(0.0, 1.0) };
    } else if t > 1.0 {
        t = 1.0;
        s = if uu <= 1e-6 { 0.0 } else { ((uv - uw) / uu).clamp(0.0, 1.0) };
    }
    len(sub(add(w, scale(u, s)), scale(v, t)))
}

/// The least flat length of a box axis for it to count as one of its sides
const FLAT_EXTENT: f32 = 0.0001;

#[cfg(test)]
pub(crate) mod tests {

    /// A wall across x = `x`, 1000 wide, as two faces of `room` letting through what `passes` says
    fn sound_wall(x: f32, room: u32, passes: u8) -> Vec<Tri> {
        let tri = |a, b, c| Tri { a, b, c, n: [-1.0, 0.0, 0.0], off: false, ajar: false, hidden: false, material: usize::MAX, room, wall: true, ray: true, passes };
        let (a, b, c, d) = ([x, -500.0, -500.0], [x, 500.0, -500.0], [x, 500.0, 500.0], [x, -500.0, 500.0]);
        vec![tri(a, b, c), tri(a, c, d)]
    }

    /// A leaf card across x = 300, rays along +x meeting it: at (15, 15) a gap of the picture, at (15, 35) a leaf.
    /// Behind it at x = 500, a wall of bark with no card. `passes` is what the card's texture lets through.
    pub(crate) fn leaf_world(passes: u8) -> CollisionWorld {
        let tri = |a, b, c, passes| Tri { a, b, c, n: [-1.0, 0.0, 0.0], off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes };
        let mut world = sound_world(vec![
            tri([300.0, 0.0, 0.0], [300.0, 0.0, 80.0], [300.0, 40.0, 0.0], passes),
            tri([500.0, 0.0, 0.0], [500.0, 0.0, 80.0], [500.0, 40.0, 0.0], 0),
        ]);
        let first = world.tris.len() - 2;
        let card = crate::leaves::LeafCard { mask: std::sync::Arc::new(crate::leaves::tests::bush()), uv: [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]] };
        world.leaf_cards.insert(first, card);
        world
    }

    const GAP: V3 = [0.0, 15.0, 15.0];
    const LEAF: V3 = [0.0, 15.0, 35.0];
    const AHEAD: V3 = [1.0, 0.0, 0.0];

    #[test]
    fn a_bullet_goes_by_a_leaf_card_and_stops_at_the_bark_behind() {
        let mut w = leaf_world(0);
        let at = |h: Option<RayHit>| h.map(|h| h.dist.round());
        let all = |w: &CollisionWorld, from: V3| {
            [at(w.bullet_hit(from, AHEAD, 900.0)), at(w.shot_hit(from, AHEAD, 900.0)), at(w.bullet_hit_in(from, AHEAD, 900.0, &[])), at(w.cover_hit_in(from, AHEAD, 900.0, &[])), at(w.line_hit_past(from, AHEAD, 900.0, &[]))]
        };
        for from in [GAP, LEAF] {
            assert_eq!(all(&w, from), [Some(300.0); 5], "off");
        }
        w.leaves = true;
        for from in [GAP, LEAF] {
            assert_eq!(all(&w, from), [Some(500.0); 5], "on");
        }
    }

    #[test]
    fn a_leaf_card_hides_behind_its_leaves_and_shows_through_its_gaps() {
        let at = |h: Option<RayHit>| h.map(|h| h.dist.round());
        // with and without gunpass on the card's texture
        for passes in [0, BULLETS] {
            let mut w = leaf_world(passes);
            let seen = |w: &CollisionWorld, from: V3| [at(w.sight_hit_in(from, AHEAD, 900.0, &[])), at(w.line_hit(from, AHEAD, 900.0)), at(w.look_hit(from, AHEAD, 900.0))];
            let today = if passes == 0 { 300.0 } else { 500.0 };
            for from in [GAP, LEAF] {
                assert_eq!(seen(&w, from), [Some(today); 3], "off, passes {passes}");
            }
            w.leaves = true;
            assert_eq!(seen(&w, GAP), [Some(500.0); 3], "a gap, passes {passes}");
            assert_eq!(seen(&w, LEAF), [Some(300.0); 3], "a leaf, passes {passes}");
        }
    }

    #[test]
    fn grenades_blasts_sound_and_the_plain_ray_meet_a_leaf_card_as_before() {
        let mut w = leaf_world(0);
        w.leaves = true;
        let at = |h: Option<RayHit>| h.map(|h| h.dist.round());
        for from in [GAP, LEAF] {
            assert_eq!(at(w.grenade_hit(from, AHEAD, 900.0)), Some(300.0));
            assert_eq!(at(w.blast_hit(from, AHEAD, 900.0)), Some(300.0));
            assert_eq!(at(w.sound_hit_in(from, AHEAD, 900.0, &[])), Some(300.0));
            assert_eq!(at(w.raycast_hit(from, AHEAD, 900.0)), Some(300.0));
            assert_eq!(at(w.heard_hit_in(from, AHEAD, 900.0, &[])), Some(300.0), "a noise, and the camera");
        }
    }

    fn sound_world(walls: Vec<Tri>) -> CollisionWorld {
        let mut w = CollisionWorld::flat_floor(-10000.0, 2000.0);
        w.add_test_tris(walls);
        w
    }

    // The lists by face say nothing past their end, so a list made before the last faces came and one made after are one
    // world to a kept walk grid: a game and the bake of its maps make them at different times
    #[test]
    fn a_face_list_made_before_or_after_the_last_faces_keys_the_same() {
        let digest = |w: &CollisionWorld| {
            let mut all = Vec::new();
            w.grid_digest(&mut |b| all.extend_from_slice(b));
            all
        };
        let mut world = CollisionWorld::flat_floor(100.0, 100.0);
        let plain = digest(&world);
        (world.unlisted, world.no_floor, world.any_slope, world.blast_kind) = (vec![false; 9], vec![false; 9], vec![false; 9], vec![LEVEL_FACE; 9]);
        assert!(plain == digest(&world), "entries that say nothing");
        for (what, set) in [("unlisted", 0), ("no floor", 1), ("any slope", 2), ("blast kind", 3)] {
            let mut w = CollisionWorld::flat_floor(100.0, 100.0);
            (w.unlisted, w.no_floor, w.any_slope, w.blast_kind) = (vec![false; 3], vec![false; 3], vec![false; 3], vec![LEVEL_FACE; 3]);
            match set {
                0 => w.unlisted[1] = true,
                1 => w.no_floor[1] = true,
                2 => w.any_slope[1] = true,
                _ => w.blast_kind[1] = SOFT_FACE,
            }
            assert!(plain != digest(&w), "{what}");
        }
    }

    #[test]
    fn changing_what_is_solid_gives_what_making_it_solid_from_the_whole_level_gives() {
        let build = || {
            let mut w = sound_world(Vec::new());
            for (x, room) in [(100.0, 1), (200.0, 2), (300.0, 3), (400.0, 2), (500.0, NO_ROOM), (150.0, 4), (350.0, 4)] {
                w.add_test_tris(sound_wall(x, room, 0));
            }
            w
        };
        // A room in part: the faces on the side of a plane (x > 250 here) only: of room 2's, the one at 400
        let part = SolidRoom { room: 2, keep: vec![[1.0, 0.0, 0.0, -250.0]], cut: Vec::new(), holes: Vec::new() };
        // A room with a cut: the faces past a plane (x > 250) do not count within a floor box (x 0 to 1000, z -300 to 300)
        let cut = SolidRoom { room: 4, keep: Vec::new(), cut: vec![Cut { plane: [-1.0, 0.0, 0.0, 250.0], within: Some([0.0, -300.0, 1000.0, 300.0]) }], holes: Vec::new() };
        // A room with a hole round x = 150 (its keep plane is that side of x = 0, with the hole farther in than the margin)
        let hole = SolidRoom { room: 4, keep: vec![[1.0, 0.0, 0.0, 0.0]], cut: Vec::new(), holes: vec![[140.0, -600.0, -600.0, 160.0, 600.0, 600.0]] };
        let steps: Vec<Option<Vec<SolidRoom>>> = vec![
            Some(vec![SolidRoom::whole(1)]),
            Some(vec![SolidRoom::whole(2), SolidRoom::whole(1)]),
            Some(vec![part.clone()]),
            Some(vec![SolidRoom::whole(3), part.clone()]),
            Some(vec![cut.clone()]),
            Some(vec![hole.clone()]),
            None,
            Some(vec![SolidRoom::whole(3)]),
            Some(Vec::new()),
        ];
        let of_room = |w: &CollisionWorld, room: u32, x: f32| w.tris.iter().filter(|t| t.room == room && t.a[0] == x).map(|t| t.hidden).collect::<Vec<_>>();
        let hidden_of = |w: &CollisionWorld| -> Vec<bool> { w.tris.iter().map(|t| t.hidden).collect() };
        let mut stepped = build();
        let mut toggled = 0;
        let mut last = hidden_of(&stepped);
        for rooms in &steps {
            stepped.set_solid_rooms(rooms.as_deref());
            let mut fresh = build();
            fresh.set_solid_rooms(rooms.as_deref());
            assert_eq!(hidden_of(&stepped), hidden_of(&fresh), "{rooms:?}");
            toggled += hidden_of(&stepped).iter().zip(&last).filter(|(a, b)| a != b).count();
            last = hidden_of(&stepped);
        }
        assert!(toggled > 0);
        // The cut hides room 4's face at 350 and the hole its face at 150, the one thing each does
        let mut w = build();
        w.set_solid_rooms(Some(&[cut.clone()]));
        assert_eq!((of_room(&w, 4, 150.0), of_room(&w, 4, 350.0)), (vec![false, false], vec![true, true]));
        w.set_solid_rooms(Some(&[hole.clone()]));
        assert_eq!((of_room(&w, 4, 150.0), of_room(&w, 4, 350.0)), (vec![true, true], vec![false, false]));
        // The partial room hides its face at 200 and keeps the one at 400 (faces are two triangles each, room 2's from the 7th)
        let mut w = build();
        w.set_solid_rooms(Some(&[part]));
        assert_eq!((of_room(&w, 2, 200.0), of_room(&w, 2, 400.0)), (vec![true, true], vec![false, false]));
        // A face added after: looked at too
        stepped.add_test_tris(sound_wall(600.0, 2, 0));
        stepped.set_solid_rooms(Some(&[SolidRoom::whole(3)]));
        assert!(stepped.tris.last().unwrap().hidden);
        // And with the same rooms again: `set_solid_rooms` itself looks at faces added since, so what asks for the same set (as
        // `Sim::swap_rooms` does not) has to call it again after adding faces
        stepped.add_test_tris(sound_wall(700.0, 2, 0));
        assert!(!stepped.tris.last().unwrap().hidden);
        stepped.set_solid_rooms(Some(&[SolidRoom::whole(3)]));
        assert!(stepped.tris.last().unwrap().hidden);
    }

    // The rooms about one man, then about another, then the first again: a part worked out before is not worked out
    // again, until a face of the room moves
    #[test]
    fn a_room_that_counted_in_part_before_is_not_worked_out_again() {
        let part = SolidRoom { room: 2, keep: vec![[1.0, 0.0, 0.0, -250.0]], cut: Vec::new(), holes: Vec::new() };
        let other = SolidRoom { room: 2, keep: vec![[-1.0, 0.0, 0.0, 250.0]], cut: Vec::new(), holes: Vec::new() };
        let mut w = sound_world(sound_wall(200.0, 2, 0));
        w.set_solid_rooms(Some(&[part.clone()]));
        let hidden = |w: &CollisionWorld| w.tris.iter().map(|t| t.hidden).collect::<Vec<_>>();
        let steps = |w: &mut CollisionWorld| {
            w.set_solid_rooms(Some(&[other.clone()]));
            let a = hidden(w);
            w.set_solid_rooms(Some(&[part.clone()]));
            (a, hidden(w))
        };
        let first = steps(&mut w);
        let before = FACES_WORKED_OUT.with(|n| n.get());
        assert_eq!(steps(&mut w), first);
        assert_ne!(first.0, first.1);
        assert_eq!(FACES_WORKED_OUT.with(|n| n.get()), before, "both sets were seen");
        // A face moved past the plane: what was kept for the room no longer holds
        let i = w.tris.len() - 1;
        let there = w.tris[i].clone();
        let shift = |p: V3| [p[0] + 200.0, p[1], p[2]];
        w.replace_face(i, Tri { a: shift(there.a), b: shift(there.b), c: shift(there.c), ..there });
        let moved = steps(&mut w);
        assert!(!moved.1[i] && first.1[i], "it counts where it is now");
        assert!(FACES_WORKED_OUT.with(|n| n.get()) > before);
    }

    #[test]
    fn a_face_moved_since_is_looked_at_again_though_its_room_counts_as_before() {
        // Room 2 in part: the faces past x = 250 only
        let part = SolidRoom { room: 2, keep: vec![[1.0, 0.0, 0.0, -250.0]], cut: Vec::new(), holes: Vec::new() };
        let mut w = sound_world(sound_wall(200.0, 2, 0));
        w.set_solid_rooms(Some(&[part.clone()]));
        let i = w.tris.len() - 1;
        assert!(w.tris[i].hidden);
        let there = w.tris[i].clone();
        let shift = |p: V3| [p[0] + 200.0, p[1], p[2]];
        w.replace_face(i, Tri { a: shift(there.a), b: shift(there.b), c: shift(there.c), ..there });
        w.set_solid_rooms(Some(&[part, SolidRoom::whole(3)]));
        assert!(!w.tris[i].hidden);
    }

    #[test]
    fn a_sound_ray_stops_at_a_wall_of_its_rooms_and_goes_through_the_faces_bullets_and_grenades_pass() {
        let ray = |w: &CollisionWorld, rooms: &[u32]| w.sound_hit_in([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 800.0, rooms).map(|h| h.dist);
        let wall = sound_world(sound_wall(300.0, 1, 0));
        assert_eq!(ray(&wall, &[1]).map(|d| d.round()), Some(300.0), "a plain wall of the listener's room stops it");
        assert_eq!(ray(&sound_world(sound_wall(300.0, 1, BULLETS)), &[1]), None, "a gunpass face does not");
        assert_eq!(ray(&sound_world(sound_wall(300.0, 1, GRENADES)), &[1]), None, "a grenadepass face does not");
        assert_eq!(ray(&sound_world(sound_wall(300.0, 1, BLASTS)), &[1]).map(|d| d.round()), Some(300.0), "a face only a blast passes still does");
    }

    #[test]
    fn a_sound_ray_meets_a_room_only_that_it_walked_into() {
        let ray = |w: &CollisionWorld, rooms: &[u32]| w.sound_hit_in([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 800.0, rooms).map(|h| h.dist);
        let other = sound_world(sound_wall(300.0, 2, 0));
        assert_eq!(ray(&other, &[1]), None, "a wall of a room the ray never entered");
        assert_eq!(ray(&other, &[1, 2]).map(|d| d.round()), Some(300.0), "the ray walked into it through a portal");
        // What belongs to no room is met whatever the rooms (a prop: which ones the original skips is not known)
        assert_eq!(ray(&sound_world(sound_wall(300.0, NO_ROOM, 0)), &[1]).map(|d| d.round()), Some(300.0));
    }
    use super::*;
    use std::path::Path;

    const RM11: &str = "data/map/rm11/rm11.map";

    /// A floor with one wall across it at x = 100, facing -x, `top` high, 1000 long
    fn walled(top: f32) -> CollisionWorld {
        let mut world = CollisionWorld::flat_floor(0.0, 1000.0);
        let tri = |a, b, c| Tri { a, b, c, n: [-1.0, 0.0, 0.0], off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 };
        world.tris.push(tri([100.0, 0.0, -500.0], [100.0, top, -500.0], [100.0, top, 500.0]));
        world.tris.push(tri([100.0, 0.0, -500.0], [100.0, top, 500.0], [100.0, 0.0, 500.0]));
        world.cells[0] = vec![0, 1, 2, 3];
        world
    }

    #[test]
    fn the_mover_pushes_an_end_point_within_reach_of_a_wall_out_to_it() {
        let world = walled(300.0);
        // Into the wall's reach: out to the radius and a half unit from it, the way the move came
        let to = world.mover_push([0.0, 0.0, 0.0], [80.0, 0.0, 20.0], 36.25, 158.0).unwrap();
        assert!((to[0] - (100.0 - 36.75)).abs() < 1e-3 && (to[2] - 20.0).abs() < 1e-3, "{to:?}");
        // Clear of it: no hit
        assert_eq!(world.mover_push([0.0, 0.0, 0.0], [60.0, 0.0, 0.0], 36.25, 158.0), None);
        // Only the end point counts: one gone right through is not stopped, nor one that starts behind
        assert_eq!(world.mover_push([0.0, 0.0, 0.0], [140.0, 0.0, 0.0], 36.25, 158.0), None);
        assert_eq!(world.mover_push([120.0, 0.0, 0.0], [90.0, 0.0, 0.0], 36.25, 158.0), None);
        // Starting within reach is allowed; an end point still within it is pushed out even going away
        let to = world.mover_push([90.0, 0.0, 0.0], [80.0, 0.0, 0.0], 36.25, 158.0).unwrap();
        assert!((to[0] - 63.25).abs() < 1e-3, "{to:?}");
        // A wall no more than 61 over the feet is stepped over, and one above the height is passed under
        assert_eq!(walled(61.0).mover_push([0.0, 0.0, 0.0], [80.0, 0.0, 0.0], 36.25, 158.0), None);
        assert_eq!(world.mover_push([0.0, -400.0, 0.0], [80.0, -400.0, 0.0], 36.25, 158.0), None);
    }

    /// A face too steep to stand on is below what flies over it, and the floor beside it is not
    #[test]
    fn a_steep_face_lies_below_what_is_over_it() {
        let mut world = CollisionWorld::flat_floor(0.0, 1000.0);
        let steep = |n| Tri { a: [1050.0, 0.0, 0.0], b: [1150.0, 0.0, 0.0], c: [1100.0, 900.0, -100.0], n, off: false, ajar: false, hidden: false, material: usize::MAX, room: 7, wall: true, ray: true, passes: 0 };
        world.add_test_tris(vec![steep([0.0, 0.11, 0.99])]);
        assert!(world.face_below([1100.0, 950.0, -50.0]) && world.face_below([0.0, 10.0, 0.0]));
        assert!(!world.face_below([1100.0, 950.0, 20.0]), "beside it, off the floor");
        assert!(!world.face_below([1100.0, 100.0, -90.0]), "it is above that");
    }

    /// A level's grid, cells of 200 over 2200 by 2200, holding `tris`
    fn gridded(tris: Vec<Tri>) -> CollisionWorld {
        let mut world = CollisionWorld::flat_floor(0.0, 1100.0);
        (world.cell, world.cols, world.rows) = (200.0, 11, 11);
        world.cells = vec![Vec::new(); 121];
        world.tris = Vec::new();
        world.add_test_tris(tris);
        world
    }

    fn face(a: V3, b: V3, c: V3, material: usize, room: u32, passes: u8) -> Tri {
        let n = cross(sub(b, a), sub(c, a));
        let n = scale(n, 1.0 / len(n).max(1e-6));
        Tri { a, b, c, n, off: false, ajar: false, hidden: false, material, room, wall: true, ray: true, passes }
    }

    #[test]
    fn a_face_nowhere_near_a_ray_is_not_tested_and_the_answers_stay() {
        // Faces at many heights and places, and rays among them
        let mut seed = 1u32;
        let mut random = move |lo: f32, hi: f32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            lo + (seed >> 8) as f32 / (1 << 24) as f32 * (hi - lo)
        };
        let tris: Vec<Tri> = (0..300).map(|i| {
            let a = [random(-1000.0, 1000.0), random(0.0, 900.0), random(-1000.0, 1000.0)];
            let b = [a[0] + random(-300.0, 300.0), a[1] + random(-200.0, 200.0), a[2] + random(-300.0, 300.0)];
            let c = [a[0] + random(-300.0, 300.0), a[1] + random(-200.0, 200.0), a[2] + random(-300.0, 300.0)];
            face(a, b, c, i, NO_ROOM, 0)
        }).collect();
        let world = gridded(tris.clone());
        let mut hits = 0;
        for _ in 0..4000 {
            let from = [random(-1000.0, 1000.0), random(0.0, 900.0), random(-1000.0, 1000.0)];
            let to = [random(-1000.0, 1000.0), random(0.0, 900.0), random(-1000.0, 1000.0)];
            let dir = scale(sub(to, from), 1.0 / len(sub(to, from)));
            let reach = len(sub(to, from));
            let every = tris.iter().filter_map(|t| crate::combat::ray_triangle(from, dir, t.a, t.b, t.c)).filter(|&d| d <= reach).min_by(f32::total_cmp);
            assert_eq!(world.shot_hit(from, dir, reach).map(|h| h.dist), every, "{from:?} to {to:?}");
            hits += every.is_some() as u32;
        }
        assert!(hits > 400, "{hits}");
        // A face well over the ray's head, and one well off its side in the same cell
        let world = gridded(vec![
            face([0.0, 500.0, 50.0], [100.0, 600.0, 50.0], [-100.0, 600.0, 50.0], 0, NO_ROOM, 0),
            face([150.0, 0.0, 50.0], [190.0, 200.0, 50.0], [170.0, 200.0, 50.0], 1, NO_ROOM, 0),
        ]);
        let before = crate::combat::RAY_TESTS.with(|n| n.get());
        assert!(world.shot_hit([10.0, 100.0, 0.0], [0.0, 0.0, 1.0], 150.0).is_none());
        assert_eq!(crate::combat::RAY_TESTS.with(|n| n.get()) - before, 0);
    }

    #[test]
    fn a_point_near_a_face_is_pushed_out_to_the_radius_and_one_behind_it_is_left() {
        // A wall facing -z
        let world = gridded(vec![face([-500.0, 0.0, 0.0], [0.0, 500.0, 0.0], [500.0, 0.0, 0.0], 0, NO_ROOM, 0)]);
        let close = |a: V3, b: V3| len(sub(a, b)) < 0.01;
        let near = world.push_out([0.0, 100.0, -10.0], 35.0);
        assert!(close(near, [0.0, 100.0, -35.0]), "{near:?}");
        assert_eq!(world.push_out([0.0, 100.0, -40.0], 35.0), [0.0, 100.0, -40.0], "farther than the radius");
        assert_eq!(world.push_out([0.0, 100.0, 10.0], 35.0), [0.0, 100.0, 10.0], "behind the face");
        // Just over a sloping edge, far from the last one: still pushed (the classic code misses it)
        let edge = world.push_out([-260.0, 260.0, -10.0], 35.0);
        assert!(edge[2] < -34.9, "{edge:?}");
    }

    #[test]
    fn a_ray_tries_no_face_far_past_the_nearest_one_it_met() {
        let wall = |z: f32| face([-900.0, 0.0, z], [900.0, 0.0, z], [0.0, 900.0, z], 0, NO_ROOM, 0);
        // A wall near the start, and fifty more in the cells far down the ray
        let tris: Vec<Tri> = std::iter::once(wall(-850.0)).chain((0..50).map(|k| wall(200.0 + k as f32 * 10.0))).collect();
        let world = gridded(tris);
        let before = crate::combat::RAY_TESTS.with(|n| n.get());
        assert_eq!(world.raycast([0.0, 100.0, -1000.0], [0.0, 0.0, 1.0], 2000.0), Some(150.0));
        let tried = crate::combat::RAY_TESTS.with(|n| n.get()) - before;
        assert!(tried <= 12, "{tried} faces tried");
    }

    #[test]
    fn a_face_put_elsewhere_is_met_where_it_now_is() {
        let wall = |x: f32| face([x, 0.0, -100.0], [x, 300.0, -100.0], [x, 0.0, 200.0], 0, NO_ROOM, 0);
        let mut world = gridded(vec![wall(100.0)]);
        assert_eq!(world.boxes.len(), world.tris.len());
        let hit = |w: &CollisionWorld| w.raycast([0.0, 50.0, 0.0], [1.0, 0.0, 0.0], 900.0);
        assert_eq!(hit(&world), Some(100.0));
        world.replace_face(0, wall(700.0));
        assert_eq!(hit(&world), Some(700.0));
        let last = world.push_face(wall(300.0));
        assert_eq!((hit(&world), world.boxes[last]), (Some(300.0), [300.0, 0.0, -100.0, 300.0, 300.0, 200.0]));
    }

    #[test]
    fn a_climbing_ray_tries_no_face_far_over_or_under_it_where_it_passes() {
        // Between the ray's ends in height, but far over it near its start and far under it near its end
        let over = |x: f32| face([x, 600.0, -40.0], [x + 60.0, 600.0, 40.0], [x, 700.0, 40.0], 0, NO_ROOM, 0);
        let under = |x: f32| face([x, 100.0, -40.0], [x + 60.0, 100.0, 40.0], [x, 200.0, 40.0], 0, NO_ROOM, 0);
        let tris: Vec<Tri> = (0..8).flat_map(|k| [over(-880.0 + k as f32 * 60.0), under(400.0 + k as f32 * 60.0)]).collect();
        let world = gridded(tris);
        let (from, to) = ([-950.0, 0.0, 0.0], [950.0, 800.0, 0.0]);
        let reach = len(sub(to, from));
        let before = crate::combat::RAY_TESTS.with(|n| n.get());
        assert_eq!(world.raycast(from, scale(sub(to, from), 1.0 / reach), reach), None);
        assert_eq!(crate::combat::RAY_TESTS.with(|n| n.get()) - before, 0);
    }

    /// The nearest face of many strewn at random, some letting bullets through and some laid twice in two rooms
    /// (`nearest_where`'s copies), is the one that trying every face of the world finds
    #[test]
    fn a_ray_through_the_grid_finds_what_trying_every_face_finds() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut draw = move |span: f32| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f32 / (1u64 << 24) as f32 * span - span / 2.0
        };
        let mut tris = Vec::new();
        for k in 0..400usize {
            // (all on the grid: a level's faces are)
            let at = [draw(1300.0), draw(600.0), draw(1300.0)];
            let size = if k % 7 == 0 { 900.0 } else { 200.0 };
            let mut corner = || [at[0] + draw(size), at[1] + draw(size), at[2] + draw(size)];
            let (a, b, c) = (corner(), corner(), corner());
            tris.push(face(a, b, c, k % 3, (k % 4) as u32, if k % 9 == 0 { BULLETS } else { 0 }));
            // The same face again in another room, letting bullets through: a copy of a solid one
            if k % 11 == 0 {
                tris.push(face(a, b, c, k % 3, 9, BULLETS));
            }
        }
        let world = gridded(tris);
        let (mut met, mut missed) = (0, 0);
        for k in 0..3000 {
            let from = [draw(2150.0), draw(600.0), draw(2150.0)];
            let to = [draw(2150.0), if k % 5 == 0 { from[1] } else { draw(600.0) }, draw(2150.0)];
            let dir = sub(to, from);
            let dir = scale(dir, 1.0 / len(dir));
            let far = if k % 2 == 0 { 700.0 } else { 4000.0 };
            let every: Vec<(f32, usize, &Tri)> = world.tris.iter().enumerate()
                .filter_map(|(i, t)| crate::combat::ray_triangle(from, dir, t.a, t.b, t.c).filter(|&d| d <= far).map(|d| (d, i, t)))
                .collect();
            let passed = |t: &Tri| t.passes & BULLETS != 0;
            let copy = |d: f32, t: &Tri| every.iter().any(|&(e, _, p)| passed(p) && (d - e).abs() < 1.0 && p.material == t.material && p.room != t.room);
            let want = every.iter().filter(|&&(d, _, t)| !passed(t) && !copy(d, t)).min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1))).map(|&(d, i, _)| (d, i));
            assert_eq!(world.nearest_where(from, dir, far, BULLETS, |_, _| true), want, "ray {k} from {from:?} along {dir:?} to {far}");
            if want.is_some() { met += 1 } else { missed += 1 }
        }
        assert!(met > 500 && missed > 100, "{met} {missed}");
    }

    /// A blast's line looks at the leaves it passes only, and finds what looking at every one finds
    #[test]
    fn a_line_tries_no_leaf_it_does_not_come_near() {
        let mut world = CollisionWorld::floor_with_door(0.0, 1000.0, &[], ([-50.0, 0.0, -2.0], [50.0, 200.0, 2.0]));
        // The grid of a real level: cells of 200
        (world.cell, world.cols, world.rows) = (200.0, 11, 11);
        world.cells = vec![Vec::new(); 121];
        for t in std::mem::take(&mut world.tris) {
            world.add_test_tris(vec![t]);
        }
        let door = world.door_tris.clone();
        let every = |world: &CollisionWorld, from: V3, dir: V3, far: f32| door.clone().any(|i| crate::combat::ray_triangle(from, dir, world.tris[i].a, world.tris[i].b, world.tris[i].c).is_some_and(|d| d <= far));
        let mut met = 0;
        for x in [-900.0, -300.0, -40.0, 0.0, 30.0, 300.0, 900.0] {
            for dir in [[0.0, 0.0, 1.0], [0.6, 0.0, 0.8], [1.0, 0.0, 0.0]] {
                let from = [x, 100.0, -400.0];
                for far in [300.0, 1200.0] {
                    let here = world.leaf_on_line(from, dir, far, None, &|_| true);
                    assert_eq!(here, every(&world, from, dir, far), "{from:?} {dir:?} {far}");
                    met += here as u32;
                }
            }
        }
        assert!(met > 2, "{met}");
        let before = crate::combat::RAY_TESTS.with(|n| n.get());
        assert!(!world.leaf_on_line([-900.0, 100.0, -400.0], [0.0, 0.0, 1.0], 1200.0, None, &|_| true));
        assert_eq!(crate::combat::RAY_TESTS.with(|n| n.get()) - before, 0);
        // Which door a face is of
        assert_eq!((0..world.tris.len()).map(|i| world.door_of(i)).collect::<Vec<_>>(), (0..world.tris.len()).map(|i| door.contains(&i).then_some(0)).collect::<Vec<_>>());
    }

    // The original's slope rule: a face of the ground's collision groups is a floor however steep,
    // and so no wall; any other face is a floor where its normal points up 0.7754 or more and else a
    // wall where it is steeper than 0.7954. Ours had a floor to 50 degrees and a wall past it.
    #[test]
    fn the_original_slopes_make_the_grounds_steep_faces_floors_and_other_steep_faces_walls() {
        let mut world = CollisionWorld::flat_floor(0.0, 1000.0);
        // A face rising `rise` a unit toward -z, 100 deep, from z = 0
        let slope = |x: f32, rise: f32| {
            let l = (1.0 + rise * rise).sqrt();
            Tri { a: [x - 50.0, 0.0, 0.0], b: [x + 50.0, 0.0, 0.0], c: [x, 100.0 * rise, -100.0], n: [0.0, 1.0 / l, rise / l], off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 }
        };
        let steep = 55f32.to_radians().tan();
        let first = world.tris.len();
        // 45 degrees, not the ground's; 55 degrees, the ground's; a normal of 0.78, not the ground's
        world.add_test_tris(vec![slope(100.0, 1.0), slope(300.0, steep), slope(500.0, 0.8023)]);
        world.any_slope.resize(world.tris.len(), false);
        world.any_slope[first + 1] = true;
        let kinds = |w: &CollisionWorld| (first..first + 3).map(|i| (w.floor_face(i, &w.tris[i]), w.wall_face(i, &w.tris[i]))).collect::<Vec<_>>();
        let ground = |w: &CollisionWorld, x: f32| w.ground_at(x, -50.0, 500.0).unwrap();
        // Walking up the ground's 55 degrees from the flat floor in front of it
        let climb = |w: &CollisionWorld| {
            let mut p = Player { pos: [300.0, 0.0, 30.0], vel_y: 0.0, on_ground: true, crouched: false };
            for _ in 0..15 {
                w.step(&mut p, [0.0, -5.0], 1.0 / 60.0);
            }
            p.pos
        };
        assert!(!world.original_slopes());
        assert_eq!(kinds(&world), [(true, false), (false, true), (true, false)]);
        assert!((ground(&world, 100.0) - 50.0).abs() < 0.01 && ground(&world, 300.0) == 0.0);
        assert_eq!(climb(&world)[1], 0.0, "climbed a wall");
        world.set_original_slopes(true);
        assert_eq!(kinds(&world), [(false, true), (true, false), (true, false)]);
        assert!(ground(&world, 100.0) == 0.0 && (ground(&world, 300.0) - 50.0 * steep).abs() < 0.01);
        assert!((ground(&world, 500.0) - 50.0 * 0.8023).abs() < 0.01);
        let up = climb(&world);
        assert!(up[2] < -30.0 && (up[1] - -up[2] * steep).abs() < 1.0, "stopped at {up:?}");
    }

    // rm13's snow slope beside a rock: walking down it from the hill, the player came into a hollow
    // whose lower side (a face of the ground, 55 degrees) was a wall to our slope rule and no floor, and
    // could not leave it downhill (the owner's runs, 2026-12-11). The ground's faces are floors however
    // steep by the original's: the walk goes on down the hill, and every way downhill from the hollow
    // leads out.
    #[test]
    fn the_rm13_hollow_beside_the_rock_is_walked_out_of_on_the_original_slopes() {
        let path = "data/map/rm13/rm13.map";
        if !Path::new(path).exists() { return; }
        let mut sim = crate::net::setup::build_sim(&crate::net::proto::Setup { map: path.to_string(), ..crate::net::lab::demo_setup() }).unwrap();
        let hollow = [33742.0, 33990.8, 28562.0];
        sim.add_player(hollow);
        // Walks from `from` toward `yaw` for `seconds`, and ends where
        let walk = |sim: &mut crate::sim::Sim, from: V3, yaw: f32, seconds: f32| {
            let y = sim.world.ground_at(from[0], from[2], from[1] + 61.0).unwrap();
            sim.players[0].player = Player { pos: [from[0], y, from[2]], vel_y: 0.0, on_ground: true, crouched: false };
            let input = crate::sim::Input { yaw: crate::sim::quantize(yaw), forward: true, ..Default::default() };
            for _ in 0..(seconds / crate::sim::TICK) as usize {
                sim.tick(&[input], crate::sim::TICK);
            }
            sim.players[0].player.pos
        };
        let flat = |a: V3, b: V3| (a[0] - b[0]).hypot(a[2] - b[2]);
        // The way down the hill the owner came, on toward the foot of the slope
        let hill = [34194.0, 34601.0, 27775.0];
        let downhill = [0.0, 22.5, 45.0, 67.5];
        assert!(!sim.world.original_slopes());
        let end = walk(&mut sim, hill, 22.5, 8.0);
        assert!(flat(end, hollow) < 100.0 && end[1] > 33950.0, "ours: came down to {end:?}, not into the hollow");
        for yaw in downhill {
            let end = walk(&mut sim, hollow, yaw, 3.0);
            assert!(flat(end, hollow) < 20.0, "ours: left the hollow toward {yaw} to {end:?}");
        }
        sim.set_original_slopes(true);
        let end = walk(&mut sim, hill, 22.5, 8.0);
        assert!(end[2] > 29300.0 && end[1] < 33700.0, "came down only to {end:?}");
        for yaw in downhill {
            let end = walk(&mut sim, hollow, yaw, 3.0);
            assert!(flat(end, hollow) > 500.0 && end[1] < hollow[1] - 100.0, "kept in the hollow toward {yaw}: {end:?}");
        }
    }

    #[test]
    fn body_distance_adds_heights_in_the_original_order() {
        // Adding feet + lo + offset and feet + (lo + offset) differ in the last bit here.
        let params = Params::default();
        let feet = [0.0, 1.00001_f32, 0.0];
        let t = Tri { a: [-100.0, 180.5, -100.0], b: [100.0, 180.5, -100.0], c: [0.0, 180.5, 100.0], n: [0.0, -1.0, 0.0],
            off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 };
        let lo = params.step_up + params.radius;
        let hi = (params.height - params.radius).max(lo);
        let expected = (0..3).map(|k| 180.5 - (feet[1] + lo + (hi - lo) * k as f32 / 2.0)).fold(f32::INFINITY, f32::min);
        assert_eq!(body_distance(&params, feet, false, &t).to_bits(), expected.to_bits());
    }

    // A face whose normal is missing is still a wall, its normal taken from its corners
    #[test]
    fn a_face_without_its_normal_still_collides() {
        let path = Path::new("data/map/m00/citystreet_large.map");
        if !path.exists() {
            eprintln!("SKIPPED: no game data");
            return;
        }
        let level = map::read(path).unwrap();
        let mut short = level.clone();
        let faces = short.geometries.objects.iter_mut().flat_map(|o| o.object_datas.iter_mut()).map(|d| &mut d.faces).max_by_key(|f| f.normals.len()).unwrap();
        faces.normals.truncate(2);
        let count = |l: &map::Map| CollisionWorld::from_map(l, Params::default()).triangle_count();
        assert_eq!(count(&short), count(&level));
    }

    #[test]
    fn frozen_leaf_bounds_enclose_every_intermediate_pose() {
        if !std::path::Path::new("data/map/rm16/rm16.map").exists() { return; }
        let map = crate::map::read(std::path::Path::new("data/map/rm16/rm16.map")).unwrap();
        let mut world = CollisionWorld::from_map(&map,Params::default());
        assert!(!world.doors.is_empty());
        for door in 0..world.doors.len() {
            for open in [0.0,0.5,0.95,1.0] {
                world.set_door_open(door,open);
                for target in [0.0,1.0] {
                    let snapshot = world.freeze_leaf(door,open,target).unwrap();
                    let body = &world.doors[door];
                    for step in 0..=20 {
                        let pose = open+(target-open)*step as f32/20.0;
                        for p in body.local.iter().flatten() {
                            let at = body.door.place(*p,pose);
                            for k in 0..3 { assert!(at[k]>=snapshot.bounds[k]-0.02 && at[k]<=snapshot.bounds[k+3]+0.02,"door={door}, open={open}, target={target}, pose={pose}"); }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn pane_requirements_cover_the_body_and_every_pane_on_a_leg() {
        for pane_count in [2, 10] {
            let mut world = CollisionWorld::flat_floor(0.0, 500.0);
            let first = world.tris.len();
            for i in 0..pane_count {
                let z = if i == 0 { 0.0 } else if i == 1 { 80.0 } else { 250.0 + i as f32 * 10.0 };
                let start = world.tris.len();
                let (a, b, c, d) = ([-100.0, 45.0, z], [100.0, 45.0, z], [100.0, 200.0, z], [-100.0, 200.0, z]);
                for (a, b, c) in [(a, b, c), (a, c, d)] {
                    world.tris.push(Tri { a, b, c, n: [0.0, 0.0, 1.0], off: false, ajar: false, hidden: false,
                        material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 });
                }
                world.groups.push((format!("pane{i}"), start..world.tris.len()));
                world.pane_bounds.push(triangle_bounds(world.tris[start..].iter()));
            }
            world.glass_tris = first..world.tris.len();
            world.pane_cells.insert(0, (0..pane_count as u32).collect());
            world.cells[0].extend((first..world.tris.len()).map(|i| i as u32));
            let (from, to) = ([120.0, 0.0, -100.0], [120.0, 0.0, 150.0]);
            // The feet line misses the pane by 20 units, but the body's side clips both panes.
            assert_eq!(world.panes_on_leg(from, to), vec![0, 1]);
            assert!(!world.pane_path_clear(from, to));
            world.switch_off("pane0");
            assert!(!world.pane_path_clear(from, to));
            assert_eq!(world.panes_on_leg(from, to), vec![0, 1]);
            world.switch_off("pane1");
            assert!(world.pane_path_clear(from, to));
            world.switch_on("pane0");
            assert!(!world.pane_path_clear(from, to));
            assert!(world.panes_on_leg([131.0, 0.0, -100.0], [131.0, 0.0, 150.0]).is_empty());
            assert!(world.panes_on_leg([0.0, 300.0, -100.0], [0.0, 300.0, 150.0]).is_empty());
            assert_eq!(world.panes_on_leg([0.0, 0.0, -40.0], [0.0, 0.0, -20.0]), vec![0]);
            assert_eq!(world.panes_on_leg([0.0, 0.0, -20.0], [0.0, 0.0, -20.0]), vec![0]);
            let p = Player::new([0.0, 0.0, -20.0]);
            assert!(world.wall_clearance_in(&p, 0) < 0.0);
            assert!(world.structural_clearance_in(&p, 0) >= 0.0);
            let (eye, dir) = ([0.0, 100.0, -100.0], [0.0, 0.0, 1.0]);
            assert!(world.sight_hit_in(eye, dir, 400.0, &[]).is_none());
            // An opaque obstacle can also have NO_ROOM and no material. Only pane triangles pass.
            let wall = world.tris.len() as u32;
            world.tris.push(Tri { a: [-100.0, 0.0, 120.0], b: [100.0, 0.0, 120.0], c: [100.0, 250.0, 120.0],
                n: [0.0, 0.0, 1.0], off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM,
                wall: true, ray: true, passes: 0 });
            world.cells[0].push(wall);
            assert!((world.bullet_hit_in(eye, dir, 400.0, &[]).unwrap().dist - 100.0).abs() < 0.1);
            assert!((world.sight_hit_in(eye, dir, 400.0, &[]).unwrap().dist - 220.0).abs() < 0.1);
        }
    }

    fn load() -> Option<CollisionWorld> {
        let path = Path::new(RM11);
        if !path.exists() {
            eprintln!("skipping: {RM11} not found");
            return None;
        }
        let level = map::read(path).expect("rm11 loads");
        Some(CollisionWorld::from_map(&level, Params::default()))
    }

    /// The floor under a point is asked of the faces over and under it alone, not of every face of its cell
    #[test]
    fn a_floor_is_looked_for_only_among_the_faces_over_the_point() {
        let mut world = CollisionWorld::flat_floor(0.0, 1000.0);
        let floor = world.tris[0].clone();
        for i in 0..20 {
            let x = 300.0 + i as f32 * 20.0;
            world.tris.push(Tri { a: [x, 50.0, 300.0], b: [x + 10.0, 50.0, 300.0], c: [x + 10.0, 50.0, 310.0], room: 7, ..floor.clone() });
        }
        world.cells[0] = (0..world.tris.len() as u32).collect();
        let tests = || crate::combat::RAY_TESTS.with(|n| n.get());
        let before = tests();
        world.floor_rooms([-500.0, 0.0, -500.0]);
        assert!(tests() - before <= 2, "{} faces tried", tests() - before);
    }

    #[test]
    fn rays_through_the_grid_meet_what_rays_against_every_face_do() {
        for name in ["rm11", "rm16", "rm05"] {
            let path = format!("data/map/{name}/{name}.map");
            let Ok(level) = map::read(Path::new(&path)) else { continue };
            let world = CollisionWorld::from_map(&level, Params::default());
            let every = |origin: V3, dir: V3, max: f32| world.tris.iter().filter(|t| world.stops_rays(t))
                .filter_map(|t| crate::combat::ray_triangle(origin, dir, t.a, t.b, t.c)).filter(|&d| d <= max).reduce(f32::min);
            // Rays from all over the level, every way, short and long; half of them at a face
            let (x0, z0) = (world.min_x, world.min_z);
            let (w, h) = (world.cols as f32 * world.cell, world.rows as f32 * world.cell);
            let mut rng = 7u64;
            let mut u = || (crate::util::next_rng(&mut rng) >> 40) as f32 / (1u64 << 24) as f32;
            let (y0, y1) = world.tris.iter().fold((f32::MAX, f32::MIN), |(a, b), t| (a.min(t.a[1]), b.max(t.a[1])));
            let (mut met, mut tried, mut tested) = (0, 0, 0);
            for k in 0..3000 {
                let mut origin = [x0 + u() * w, y0 + u() * (y1 - y0), z0 + u() * h];
                let (yaw, pitch) = (u() * std::f32::consts::TAU, (u() - 0.5) * if k % 10 == 0 { 3.1 } else { 0.6 });
                let mut dir = [yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos()];
                if k % 2 == 1 {
                    let t = &world.tris[(u() * world.tris.len() as f32) as usize % world.tris.len()];
                    let mid = [0, 1, 2].map(|c| (t.a[c] + t.b[c] + t.c[c]) / 3.0);
                    origin = [0, 1, 2].map(|c| mid[c] - dir[c] * 1500.0);
                    dir = [0, 1, 2].map(|c| (mid[c] - origin[c]) / 1500.0);
                }
                let max = if k % 4 < 2 { 300.0 } else { 20000.0 };
                let (fast, slow) = (world.raycast(origin, dir, max), every(origin, dir, max));
                tested += world.tris_along(origin, dir, max).len();
                assert_eq!(fast.is_some(), slow.is_some(), "{name}: {origin:?} along {dir:?} for {max}: {fast:?} {slow:?}");
                if let (Some(a), Some(b)) = (fast, slow) {
                    assert!((a - b).abs() < 0.01, "{name}: {origin:?} along {dir:?}: {a} {b}");
                    met += 1;
                }
                tried += 1;
            }
            assert!(met > tried / 10, "{name}: only {met} of {tried} met anything");
            // And a ray tests only the faces near it, not the whole level
            assert!(tested / tried < world.tris.len() / 10, "{name}: {} of {} faces a ray", tested / tried, world.tris.len());
        }
    }

    // On rm11 the stairs of room 121 climb through the ceiling of room 119 (y 33127, facing
    // down). Standing on a tread just under it, or on one level with it, the floor is 121's.
    #[test]
    fn a_ceiling_is_not_a_floor() {
        let Some(w) = load() else { return };
        assert_eq!(w.floor_rooms([29901.1, 33087.0, 40031.7]), vec![121], "a tread under 119's ceiling");
        assert_eq!(w.floor_rooms([29840.9, 33127.0, 39965.3]), vec![121], "a tread level with 119's ceiling");
        assert_eq!(w.floor_rooms([29700.0, 32767.0, 39700.0]), vec![119], "119's own floor");
    }

    // cl04's exterior (room 25) has a face that looks up at y 32582, under the whole house and over
    // its cellar stairs (room 26), which the level does not list among the exterior's floors. With
    // the list, the stairs under it are the floor there, and the listed grass outside still is.
    #[test]
    fn on_cl04_the_sheet_under_the_exterior_is_no_floor_with_the_floor_list() {
        let path = Path::new("data/map/cl04/cl04.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let level = map::read(path).expect("cl04 loads");
        let sht = crate::sht::read_with_planes(path, &level).expect("cl04's .sht");
        let mut w = CollisionWorld::from_map(&level, Params::default());
        w.set_listed_floors(&level, &sht);
        // Over a step 125 under the landing
        let (x, z) = (31785.0, 34339.0);
        assert_eq!(w.ground_at(x, z, 32640.0), Some(32582.0), "every face that looks up a floor");
        assert_eq!(w.floor_rooms([x, 32597.0, z]), vec![25]);
        w.set_floor_list(true);
        assert_eq!(w.ground_at(x, z, 32640.0), Some(32457.0));
        assert_eq!(w.floor_rooms([x, 32467.0, z]), vec![26]);
        assert_eq!(w.ground_at(31535.0, z, 32700.0), Some(32667.0), "the grass");
        // Without the file's list nothing changes
        let mut plain = CollisionWorld::from_map(&level, Params::default());
        plain.set_floor_list(true);
        assert_eq!(plain.ground_at(x, z, 32640.0), Some(32582.0));
    }

    /// A level, its world with the floor list read from its `.sht`, or None without the game data
    fn listed_world(name: &str) -> Option<(map::Map, CollisionWorld)> {
        let path = std::path::PathBuf::from(format!("data/map/{name}/{name}.map"));
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return None;
        }
        let level = map::read(&path).expect("the level loads");
        let sht = crate::sht::read_with_planes(&path, &level).expect("its .sht");
        let mut w = CollisionWorld::from_map(&level, Params::default());
        w.set_listed_floors(&level, &sht);
        Some((level, w))
    }

    // cl16's walkway in room 20 has an edge at x 21299.73 with nothing below it. A body walked along it
    // at x 21299.6, a hair over, stood on no floor under the point, and fell for ever (the owner's
    // watched man, 2026-12-14). With the edge held it keeps standing, as the original's refused
    // move leaves it.
    fn walk_the_cl16_edge(hold: bool) -> (f32, [f32; 3]) {
        let (_, mut w) = listed_world("cl16").expect("cl16");
        w.set_original_slopes(true);
        w.set_floor_list(true);
        w.set_edge_hold(hold);
        let mut p = Player::new([21299.6, 32266.412, 32324.0]);
        p.on_ground = true;
        let mut lowest = f32::MAX;
        for _ in 0..150 {
            w.step(&mut p, [0.0, 7.0], 1.0 / 30.0);
            lowest = lowest.min(p.pos[1]);
        }
        (lowest, p.pos)
    }

    #[test]
    fn on_cl16_a_body_a_hair_off_the_walkways_edge_falls_without_the_hold() {
        if !std::path::Path::new("data/map/cl16/cl16.map").exists() {
            return;
        }
        let (lowest, _) = walk_the_cl16_edge(false);
        assert!(lowest < 31000.0, "stayed at {lowest}");
    }

    #[test]
    fn on_cl16_a_body_walking_the_walkways_edge_stays_on_it() {
        if !std::path::Path::new("data/map/cl16/cl16.map").exists() {
            return;
        }
        let (lowest, at) = walk_the_cl16_edge(true);
        assert!(lowest > 32260.0, "fell to {lowest}");
        assert!(at[2] > 33000.0, "stopped at {at:?}");
    }

    // sp02's snow south of its listed floors (room 100, below z 24000) is ground the level does not
    // list: walking off the listed floor's edge onto it, a body is stopped at the edge, as the
    // original refuses a move onto no listed floor; with every face a floor it walks on
    #[test]
    fn with_the_floor_list_a_body_walking_off_the_listed_floor_is_stopped_at_its_edge() {
        let Some((_, mut w)) = listed_world("sp02") else { return };
        let walk = |w: &CollisionWorld| {
            let mut p = Player::new([32230.0, 33256.117, 24010.0]);
            p.on_ground = true;
            for _ in 0..120 {
                w.step(&mut p, [0.0, -5.0], 1.0 / 60.0);
            }
            p.pos
        };
        let before = walk(&w);
        assert!(before[2] < 23500.0, "walked on over the snow to {before:?}");
        w.set_floor_list(true);
        assert!(w.ground_at(32230.0, 23900.0, 33256.0 + 61.0).is_none(), "a floor under the snow");
        let after = walk(&w);
        assert!(after[2] > 23980.0 && after[2] <= 24010.0, "stopped at the edge, not at {after:?}");
    }

    // cl05's water (room 110, 05_water1) is no floor the level lists; its listed bottom is 70 under
    // it. With the floor list on a body stands on the bottom.
    #[test]
    fn with_the_floor_list_water_over_a_listed_bottom_is_no_floor() {
        let Some((level, mut w)) = listed_world("cl05") else { return };
        let (x, z, top) = (28540.0, 35700.0, 32837.0 + 61.0);
        let surface = w.ground_at(x, z, top).expect("the water");
        let hit = w.raycast_hit([x, surface + 30.0, z], [0.0, -1.0, 0.0], 60.0).expect("the water's face");
        assert_eq!(hit.material.and_then(|m| level.materials.materials.get(m)).map(|m| m.filename.as_str()), Some("05_water1.bmp"));
        let room = hit.room.expect("the water's room");
        assert!(w.floors_in(room, x, z).iter().any(|&y| (y - surface).abs() < 1.0));
        w.set_floor_list(true);
        let bottom = w.ground_at(x, z, top).expect("the bottom");
        assert!(bottom < surface - 60.0 && bottom > surface - 80.0, "the bottom at {bottom}, the water at {surface}");
        assert!(!w.floors_in(room, x, z).iter().any(|&y| (y - surface).abs() < 1.0), "the water still a floor of room {room}");
    }

    // rm02's deck is in two rooms with no portal between them, the deck (100) and the ship's
    // outside (605), and each has a floor there at the same height: both are under the feet
    #[test]
    fn two_rooms_can_share_a_floor() {
        let path = Path::new("data/map/rm02/rm02.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let w = CollisionWorld::from_map(&map::read(path).expect("rm02 loads"), Params::default());
        for at in [[39365.4, 32777.0, 30775.0], [39625.4, 32777.0, 31021.8], [39448.5, 32777.0, 30826.9]] {
            let mut rooms = w.floor_rooms(at);
            rooms.sort();
            assert_eq!(rooms, vec![100, 605], "the deck at {at:?}");
        }
    }

    #[test]
    fn a_crouched_player_stands_only_where_there_is_head_room() {
        // A floor, and a slab over half of it (x from 0 on) at `height`
        let under_slab = |height: f32| {
            let mut w = CollisionWorld::flat_floor(0.0, 1000.0);
            let n = [0.0, -1.0, 0.0];
            let tri = |a, b, c| Tri { a, b, c, n, off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 };
            let at = |x: f32, z: f32| [x, height, z];
            w.tris.push(tri(at(0.0, -1000.0), at(1000.0, 1000.0), at(1000.0, -1000.0)));
            w.tris.push(tri(at(0.0, -1000.0), at(0.0, 1000.0), at(1000.0, 1000.0)));
            w.cells[0].extend([2, 3]);
            w
        };
        let crouched = |x: f32| Player { pos: [x, 0.0, 0.0], vel_y: 0.0, on_ground: true, crouched: true };
        let low = under_slab(150.0);
        assert!(!low.room_to_stand(&crouched(500.0)));
        assert!(low.room_to_stand(&crouched(-500.0)));
        // Clear of the slab's edge by the body's width, there is room
        assert!(low.room_to_stand(&crouched(-30.0)));
        // A slab above a standing head is no bar
        assert!(under_slab(200.0).room_to_stand(&crouched(500.0)));
        // Nor one below the crouched head, which the crouched body already fits under
        assert!(under_slab(100.0).room_to_stand(&crouched(500.0)));
    }

    #[test]
    fn a_triangle_reaches_into_a_box_only_where_it_crosses_it() {
        let (a, b, c) = ([0.0, 0.0, 10.0], [100.0, 0.0, 10.0], [0.0, 100.0, 10.0]);
        let wall = Tri { a, b, c, n: [0.0, 0.0, 1.0], off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 };
        // The triangle's middle is outside, but its corner is in the box
        assert!(reaches_into(&wall, &[-5.0, -5.0, 5.0, 5.0, 5.0, 15.0]));
        // Beside the plane, and past the slanted edge
        assert!(!reaches_into(&wall, &[-5.0, -5.0, 11.0, 5.0, 5.0, 15.0]));
        assert!(!reaches_into(&wall, &[60.0, 60.0, 5.0, 90.0, 90.0, 15.0]));
    }

    // On rm11 a door at (33562, 33167, 34767) hangs on its hinge with the leaf along +z. A
    // ray across its middle hits it closed and passes it open.
    // A swinging leaf stops a body until it has turned 30 degrees, and none after it; without the rule it stops one at any angle
    #[test]
    fn an_open_leaf_stops_no_body() {
        let path = Path::new("data/map/rm11/rm11.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let level = map::read(path).expect("rm11 loads");
        let mut world = CollisionWorld::from_map(&level, Params::default());
        let doors = crate::door::doors(&level);
        let k = doors.iter().position(|d| d.name == "210_doorknobinterior01").expect("the door is there");
        let crate::door::Motion::Swing { angle } = doors[k].motion else { unreachable!() };
        let body = &world.doors[k];
        let stopped = |w: &CollisionWorld| w.tris[w.doors[k].range.clone()].iter().any(|t| w.stops_body(t));
        assert!(!body.range.is_empty() && stopped(&world));
        let at = |turned: f32| turned / angle.abs();
        world.set_door_open(k, 1.0);
        assert!(stopped(&world), "without the rule an open leaf stops a body");
        world.open_leaves = true;
        assert!(!stopped(&world));
        world.set_door_open(k, at(0.52));
        assert!(stopped(&world));
        world.set_door_open(k, at(0.53));
        assert!(!stopped(&world));
        world.set_door_open(k, 0.0);
        assert!(stopped(&world));
    }

    #[test]
    fn a_closed_door_stops_a_ray_and_an_open_one_does_not() {
        let path = Path::new("data/map/rm11/rm11.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let level = map::read(path).expect("rm11 loads");
        let mut w = CollisionWorld::from_map(&level, Params::default());
        let index = w.doors().position(|d| d.name == "210_doorknobinterior01").expect("the door is there");
        let door = w.doors().nth(index).unwrap().clone();
        let middle = door.place([0.0, 130.0, 60.0], 0.0);
        let from = [middle[0] - 60.0, middle[1], middle[2]];
        let hit = w.raycast_hit(from, [1.0, 0.0, 0.0], 150.0).expect("the closed door is in the way");
        assert!((hit.dist - 60.0).abs() < 10.0, "{}", hit.dist);

        w.set_door_open(index, 1.0);
        assert!(w.raycast_hit(from, [1.0, 0.0, 0.0], 150.0).is_none(), "an open door lets it through");
        // And the leaf is now across where the ray started: along x, at the hinge's z
        let end = door.place([0.0, 130.0, 120.0], 1.0);
        assert!((end[2] - door.origin[2]).abs() < 0.01);
        let along = [(end[0] - door.origin[0]).signum(), 0.0, 0.0];
        let across = w.raycast_hit([door.origin[0] + along[0] * 60.0, middle[1], door.origin[2] - 40.0], [0.0, 0.0, 1.0], 80.0);
        assert!(across.is_some_and(|h| (h.dist - 40.0).abs() < 10.0), "the open leaf is in the way along x");

        w.set_door_open(index, 0.0);
        assert!(w.raycast_hit(from, [1.0, 0.0, 0.0], 150.0).is_some(), "and shut again");
    }

    // From inside the plane on rm05, looking at the cabin wall: the plane's hull
    // (part of the exterior, room 100) overlaps the cabin and used to get hit first
    #[test]
    fn the_exterior_does_not_stop_bullets_inside_the_plane() {
        let path = Path::new("data/map/rm05/rm05.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return;
        }
        let level = map::read(path).expect("rm05 loads");
        let mut w = CollisionWorld::from_map(&level, Params::default());
        let eye = [37792.9, 33272.0, 35970.0];
        let dir = [0.797, -0.007, 0.605];
        let all = w.raycast_hit(eye, dir, 20000.0).expect("hits something");
        assert_eq!(all.room, Some(100), "the hull is hit first with every room solid");

        // Room 401 and the rooms its portals lead to
        w.set_active_rooms(Some(&[301, 401, 402]));
        let near = w.raycast_hit(eye, dir, 20000.0).expect("hits the cabin wall");
        assert_eq!(near.room, Some(401));
        assert!(near.dist > all.dist);

        w.set_active_rooms(None);
        assert_eq!(w.raycast_hit(eye, dir, 20000.0).unwrap().room, Some(100));
    }

    // Spawn used by the wireframe example, in MAP space (camera Z is negated)
    const SPAWN: V3 = [33924.6, 33307.0, 30028.3];

    // Spawn point standing on the floor, so tests start grounded
    fn grounded(w: &CollisionWorld) -> Player {
        let mut p = Player::new(SPAWN);
        for _ in 0..240 {
            w.step(&mut p, [0.0, 0.0], 1.0 / 60.0);
        }
        assert!(p.on_ground);
        p
    }

    // Walk straight at the middle of window 02_glass in citystreet_large (its pane is at z = 34727)
    fn walk_at_window(w: &CollisionWorld) -> f32 {
        let mut p = Player::new([32267.0, 33317.0, 34850.0]);
        for _ in 0..240 {
            w.step(&mut p, [0.0, 0.0], 1.0 / 60.0);
        }
        assert!(p.on_ground);
        for _ in 0..60 {
            w.step(&mut p, [0.0, -10.0], 1.0 / 60.0);
        }
        p.pos[2]
    }

    /// For each face of `texture` on `map_path`, whether a bullet, a grenade and a blast sent
    /// straight at it from 50 units in front are stopped by that texture
    fn stopped_by(map_path: &str, texture: &str) -> Option<Vec<[bool; 3]>> {
        let level = map::read(Path::new(map_path)).ok()?;
        let w = CollisionWorld::from_map(&level, Params::default());
        let is_texture = |m: Option<usize>| m.and_then(|m| level.materials.materials.get(m)).is_some_and(|m| m.filename.eq_ignore_ascii_case(texture));
        let mut out = Vec::new();
        for object in &level.geometries.objects {
            for od in object.object_datas.iter().filter(|od| is_texture(Some(od.material as usize))) {
                for &(i0, i1, i2) in &od.faces.face_indices {
                    let [a, b, c] = [i0, i1, i2].map(|i| { let v = &object.vertices[i as usize]; [v.x, v.y, v.z] });
                    let g = cross(sub(b, a), sub(c, a));
                    if len(g) < 1.0 {
                        continue;
                    }
                    let n = scale(g, 1.0 / len(g));
                    let from = add(scale(add(add(a, b), c), 1.0 / 3.0), scale(n, 50.0));
                    let back = scale(n, -1.0);
                    // Only where nothing else stands in front of the face
                    if w.raycast_hit(from, back, 100.0).is_some_and(|h| is_texture(h.material)) {
                        let hits = [w.bullet_hit(from, back, 100.0), w.grenade_hit(from, back, 100.0), w.blast_hit(from, back, 100.0)];
                        out.push(hits.map(|h| is_texture(h.and_then(|h| h.material))));
                    }
                }
            }
        }
        Some(out)
    }

    // Rommel.CXP: rm13's chain fence lets bullets through but not grenades, rm06's railing both.
    // A blast goes wherever a bullet does: through the fence, as in the original.
    #[test]
    fn bullets_and_grenades_go_through_the_faces_the_game_lets_them() {
        if let Some(fence) = stopped_by("data/map/rm13/rm13.map", "rm13_chainfence.bmp") {
            assert!(fence.len() >= 8, "{} fence faces", fence.len());
            assert!(fence.iter().all(|&[bullet, grenade, blast]| !bullet && grenade && !blast), "{fence:?}");
        }
        if let Some(rail) = stopped_by("data/map/rm06/rm06.map", "cha_rail_01.bmp") {
            assert!(rail.len() >= 8, "{} railing faces", rail.len());
            assert!(rail.iter().all(|&[bullet, grenade, blast]| !bullet && !grenade && !blast), "{rail:?}");
        }
    }

    // rm12's catwalk railing lets bullets through in the original and stops grenades: its .bmp has
    // no properties of its own, and its .tga namesake's are gunpass only. Its collision groups
    // are not flagged 8.
    #[test]
    fn bullets_go_through_the_catwalk_railing_and_grenades_do_not() {
        let Some(rail) = stopped_by("data/map/rm12/rm12.map", "rail_metal_opera_01.bmp") else { return };
        assert!(rail.len() >= 8, "{} railing faces", rail.len());
        assert!(rail.iter().all(|&[bullet, grenade, blast]| !bullet && grenade && !blast), "{rail:?}");
    }

    // rm15's camouflage net over room 504 lets grenades through in the original, though its texture
    // is gunpass only: its collision groups are flagged 8. The exterior (room 507) has a copy that
    // is not, which does not count for someone standing under the net, as the game picks the rooms.
    #[test]
    fn grenades_go_through_the_camouflage_net() {
        let Ok(level) = map::read(Path::new("data/map/rm15/rm15.map")) else { return };
        let mut w = CollisionWorld::from_map(&level, Params::default());
        let vis = crate::visibility::Visibility::new(&level);
        let (x, z) = (27264.0, 32037.0);
        let ground = w.ground_at(x, z, 29200.0).expect("ground under the net");
        let (feet, eye) = ([x, ground, z], [x, ground + 165.0, z]);
        let around = vis.player_rooms(&level, feet, None);
        let floors: Vec<u32> = w.floor_rooms([x, ground - 10.0, z]).into_iter().filter(|&n| vis.is_room(n)).collect();
        assert!(floors.contains(&504), "standing in {floors:?}, not under the net");
        w.set_solid_rooms(Some(&vis.solid_rooms(&level, &floors, &around, &[feet, eye])));
        let net = |h: Option<RayHit>| h.and_then(|h| h.material).and_then(|m| level.materials.materials.get(m)).is_some_and(|m| m.filename == "15_net_camo.tga");
        let up = [0.0, 1.0, 0.0];
        assert!(net(w.raycast_hit(eye, up, 1000.0)), "no net over {eye:?}");
        assert!(!net(w.grenade_hit(eye, up, 1000.0)), "the net stopped a grenade");
        assert!(!net(w.bullet_hit(eye, up, 1000.0)), "the net stopped a bullet");
    }

    // rm05's cargo netting is one texture, without gunpass. The original lets shots and grenades
    // through the netting wall in room 202 and stops shots at the netting cage in room 316: the
    // wall's collision groups are flagged 8, the cage's are not.
    #[test]
    fn bullets_go_through_the_netting_wall_and_not_the_cage() {
        let Ok(level) = map::read(Path::new("data/map/rm05/rm05.map")) else { return };
        let w = CollisionWorld::from_map(&level, Params::default());
        let netting = |h: Option<RayHit>| h.and_then(|h| h.material).and_then(|m| level.materials.materials.get(m)).is_some_and(|m| m.filename == "05_cargonetting_48_24_24.bmp");
        let west = [-1.0, 0.0, 0.0];
        let wall = [37657.0, 32482.0, 32649.8];
        assert!(netting(w.raycast_hit(wall, west, 400.0)), "no netting wall west of {wall:?}");
        assert!(!netting(w.bullet_hit(wall, west, 400.0)), "the netting wall stopped a bullet");
        assert!(!netting(w.grenade_hit(wall, west, 400.0)), "the netting wall stopped a grenade");
        assert!(!netting(w.blast_hit(wall, west, 400.0)), "the netting wall stopped a blast");
        let cage = [38013.6, 32932.0, 31328.8];
        assert!(netting(w.raycast_hit(cage, west, 400.0)), "no netting cage west of {cage:?}");
        assert!(netting(w.bullet_hit(cage, west, 400.0)), "a bullet went through the netting cage");
    }

    /// A floor with one face standing in the plane x = 0 whose normal points to +x
    fn one_face() -> CollisionWorld {
        let mut w = CollisionWorld::floor_with_boxes(0.0, 1000.0, &[]);
        let at = w.tris.len() as u32;
        w.tris.push(Tri { a: [0.0, 0.0, -100.0], b: [0.0, 300.0, 0.0], c: [0.0, 0.0, 100.0], n: [1.0, 0.0, 0.0], off: false, ajar: false, hidden: false, material: 0, room: NO_ROOM, wall: true, ray: true, passes: 0 });
        for cell in &mut w.cells {
            cell.push(at);
        }
        w
    }

    const FROM_FRONT: (V3, V3) = ([100.0, 100.0, 0.0], [-1.0, 0.0, 0.0]);
    const FROM_BEHIND: (V3, V3) = ([-100.0, 100.0, 0.0], [1.0, 0.0, 0.0]);

    #[test]
    fn a_level_face_stops_a_blast_from_its_front_only() {
        let w = one_face();
        let open = |_| false;
        assert!(w.blast_line(FROM_FRONT.0, FROM_FRONT.1, 200.0, None, &open).is_some());
        assert!(w.blast_line(FROM_BEHIND.0, FROM_BEHIND.1, 200.0, None, &open).is_none());
        assert!(w.flash_line(FROM_FRONT.0, FROM_FRONT.1, 200.0, None, &|_| false).is_some());
        assert!(w.flash_line(FROM_BEHIND.0, FROM_BEHIND.1, 200.0, None, &|_| false).is_none());
    }

    #[test]
    fn a_texture_that_lets_shots_through_stops_a_blast_all_the_same() {
        let mut w = one_face();
        w.passes = vec![BULLETS | GRENADES | BLASTS];
        assert!(w.blast_hit(FROM_FRONT.0, FROM_FRONT.1, 200.0).is_none(), "the older rule let it through");
        assert!(w.blast_line(FROM_FRONT.0, FROM_FRONT.1, 200.0, None, &|_| false).is_some());
    }

    #[test]
    fn a_doors_leaf_stops_a_blast_only_where_the_caller_says_it_does_and_never_a_flash() {
        let w = CollisionWorld::floor_with_door(0.0, 3000.0, &[], ([-50.0, 0.0, -2.0], [50.0, 200.0, 2.0]));
        for (from, dir) in [([0.0, 100.0, -100.0], [0.0, 0.0, 1.0]), ([0.0, 100.0, 100.0], [0.0, 0.0, -1.0])] {
            assert!(w.blast_line(from, dir, 200.0, None, &|_| false).is_none(), "{from:?}");
            assert!(w.blast_line(from, dir, 200.0, None, &|d| d == 0).is_some(), "{from:?}");
            assert!(w.flash_line(from, dir, 200.0, None, &|_| false).is_none(), "{from:?}");
        }
    }

    // A closed door stops a blast only when its record says it is indestructible, however it moves:
    // rm09's sliding doors all are, rm13's turning ones are not
    #[test]
    fn a_blast_goes_through_every_closed_door_but_an_indestructible_one() {
        let mut checked = [0, 0];
        for name in ["data/map/rm09/rm09.map", "data/map/rm13/rm13.map"] {
            let Ok(level) = map::read(Path::new(name)) else { return };
            let w = CollisionWorld::from_map(&level, Params::default());
            let stops: Vec<bool> = w.doors.iter().map(|b| crate::door::breaking(&b.door).toughness == crate::door::Toughness::Indestructible).collect();
            for (d, body) in w.doors.iter().enumerate() {
                for t in &w.tris[body.range.clone()] {
                    let from = add(scale(add(add(t.a, t.b), t.c), 1.0 / 3.0), scale(t.n, 30.0));
                    let back = scale(t.n, -1.0);
                    // Where the leaf is the first thing in the way, and no level face lies just behind it
                    if !w.raycast_hit(from, back, 60.0).is_some_and(|h| (h.dist - 30.0).abs() < 0.5 && h.door == Some(d)) || w.flash_line(from, back, 31.0, None, &|_| false).is_some() {
                        continue;
                    }
                    let hit = w.blast_line(from, back, 31.0, None, &|k| stops[k]);
                    assert_eq!(hit.is_some(), stops[d], "{name} {} from {from:?}: {hit:?}", body.door.name);
                    checked[usize::from(stops[d])] += 1;
                }
            }
        }
        assert!(checked.iter().all(|&n| n > 10), "{checked:?} faces of doors that let a blast through and stop it");
    }

    /// Every indestructible object of the shipped levels, by whether rays find a body on it
    #[test]
    fn an_object_with_no_body_for_rays_stops_no_blast_however_strong_it_is() {
        // Every indestructible object of a level as its file has it, then with its body for rays taken away
        let mut checked = [0, 0];
        for dir in std::fs::read_dir("data/map").into_iter().flatten().flatten() {
            let name = dir.file_name().to_string_lossy().to_string();
            let Ok(mut level) = map::read(&dir.path().join(format!("{name}.map"))) else { continue };
            for solid in [true, false] {
                let mut faces = Vec::new();
                for d in &mut level.dynamic_objects.dynamic_objects {
                    let (map::DynamicObjectKind::Dynamic { common, .. } | map::DynamicObjectKind::Animation { common, .. }) = &mut d.kind else { continue };
                    if crate::door::Toughness::of(&common.destruction_category) != crate::door::Toughness::Indestructible {
                        continue;
                    }
                    if !solid {
                        common.collision_type_3d = "none".to_string();
                    }
                    let stops = crate::door::RayBody::of(&common.collision_type_3d) != crate::door::RayBody::None;
                    if let Some(object) = level.geometries.objects.iter().position(|o| o.name.eq_ignore_ascii_case(&d.name)) {
                        faces.push((object, stops));
                    }
                }
                if faces.is_empty() {
                    break;
                }
                let w = CollisionWorld::from_map(&level, Params::default());
                for (object, stops) in faces {
                    for (i, _) in w.sources.iter().enumerate().filter(|(_, s)| s.0 as usize == object) {
                        assert!(stops || w.blast_kind[i] == SOFT_FACE, "{name} {object} {i}");
                        checked[usize::from(stops)] += 1;
                    }
                }
            }
            if checked[0] > 0 {
                break;
            }
        }
        eprintln!("{checked:?} faces of indestructible objects without and with a body for rays");
    }

    // rm13's chain fence: its faces all face +x, so it stops a blast from that side and lets one through from the other
    #[test]
    fn rm13s_chain_fence_stops_a_blast_from_its_front_only() {
        let Ok(level) = map::read(Path::new("data/map/rm13/rm13.map")) else { return };
        let w = CollisionWorld::from_map(&level, Params::default());
        let properties = crate::cxp::TextureProperties::load_or_warn();
        let mut checked = 0;
        // The fence's texture is on 8 faces, all facing +x; a lamp's, also let through by shots, has faces both ways
        let one_sided = |material: usize| {
            let faces: Vec<&Tri> = w.tris.iter().filter(|t| t.material == material).collect();
            faces.len() == 8 && faces.iter().all(|t| t.n[0] > 0.99)
        };
        for t in &w.tris {
            if !one_sided(t.material) {
                continue;
            }
            let Some(m) = level.materials.materials.get(t.material) else { continue };
            if !properties.of_material(&m.filename).is_some_and(|p| p.gun_pass && !p.grenade_pass) || t.passes != 0 {
                continue;
            }
            let mid = scale(add(add(t.a, t.b), t.c), 1.0 / 3.0);
            let (front, behind) = (add(mid, scale(t.n, 5.0)), add(mid, scale(t.n, -5.0)));
            assert!(w.blast_line(front, scale(t.n, -1.0), 8.0, None, &|_| false).is_some(), "from the front at {mid:?}");
            assert!(w.blast_line(behind, t.n, 8.0, None, &|_| false).is_none(), "from behind at {mid:?}");
            checked += 1;
        }
        assert!(checked >= 8, "{checked} fence faces");
    }

    // An object that can be destroyed (a television) stops no blast, though a bullet strikes it
    #[test]
    fn a_destructible_object_of_the_map_stops_no_blast() {
        if crate::test_data_missing() {
            return;
        }
        let mut checked = 0;
        for (_, _, name) in crate::levels::list_levels() {
            let Ok(level) = map::read(Path::new(&name)) else { continue };
            let soft: Vec<usize> = level.geometries.objects.iter().enumerate().filter(|(_, o)| level.dynamic_objects.dynamic_objects.iter().any(|d| match &d.kind {
                map::DynamicObjectKind::Dynamic { common, .. } => d.name.eq_ignore_ascii_case(&o.name) && crate::door::Toughness::of(&common.destruction_category) != crate::door::Toughness::Indestructible,
                _ => false,
            })).map(|(i, _)| i).collect();
            if soft.is_empty() {
                continue;
            }
            let w = CollisionWorld::from_map(&level, Params::default());
            for (i, t) in w.tris.iter().enumerate() {
                if !w.sources.get(i).is_some_and(|s| soft.contains(&(s.0 as usize))) || !t.ray {
                    continue;
                }
                let mid = scale(add(add(t.a, t.b), t.c), 1.0 / 3.0);
                let from = add(mid, scale(t.n, 0.2));
                let hit = w.blast_line(from, scale(t.n, -1.0), 0.4, None, &|_| false);
                if w.raycast_hit(from, scale(t.n, -1.0), 0.4).is_some() && hit.is_none() {
                    checked += 1;
                }
            }
            if checked > 0 {
                println!("{}: {checked} faces of destructible objects let a blast through", name.display());
                break;
            }
        }
        assert!(checked > 0, "no level has a destructible object");
    }

    #[test]
    fn glass_stops_bullets_until_it_breaks() {
        let Ok(level) = map::read(Path::new("data/map/m00/citystreet_large.map")) else {
            eprintln!("SKIPPED: no data/map/m00/citystreet_large.map");
            return;
        };
        let mut w = CollisionWorld::from_map(&level, Params::default());
        let shoot = |w: &CollisionWorld| w.raycast([32267.0, 33467.0, 34850.0], [0.0, 0.0, -1.0], 2000.0);
        // The glass is 123 units ahead, and the player is stopped by it too
        assert!((shoot(&w).unwrap() - 123.0).abs() < 1.0);
        assert!(walk_at_window(&w) > 34727.0 + 20.0);
        // Once broken the bullet carries on to whatever is outside
        w.switch_off("02_glass");
        assert!(shoot(&w).map_or(true, |d| d > 130.0));
    }

    #[test]
    fn a_broken_high_window_still_has_a_sill() {
        let Ok(level) = map::read(Path::new("data/map/m00/citystreet_large.map")) else {
            eprintln!("SKIPPED: no data/map/m00/citystreet_large.map");
            return;
        };
        let mut world = CollisionWorld::from_map(&level, Params::default());
        let pane = world.groups.iter().position(|(name, _)| name == "02_glass").unwrap();
        let mut body = Player::new([32267.0, 33317.0, 34850.0]);
        for _ in 0..240 { world.step(&mut body, [0.0, 0.0], 1.0 / 60.0); }
        let floor = body.pos[1];
        // The sill is 60 high: a step in the original's rule (under 61), so the body is stepped
        // out over it once the glass is gone (this was over a step at the old guess of 45)
        let sill = world.pane_bounds[pane][1] - floor;
        assert!(sill > 50.0 && sill < world.params.step_up, "sill {sill}");
        world.switch_off("02_glass");
        for _ in 0..120 { world.step(&mut body, [0.0, -10.0], 1.0 / 60.0); }
        assert!(body.pos[2] > 34727.0 + 20.0);
        assert!((body.pos[1] - floor).abs() <= world.params.step_up);
    }

    #[test]
    fn builds_world_from_all_geometry() {
        let Some(w) = load() else { return };
        assert!(w.triangle_count() > 20_000, "got {}", w.triangle_count());
    }

    #[test]
    fn finds_floor_below_spawn() {
        let Some(w) = load() else { return };
        let g = w.ground_at(SPAWN[0], SPAWN[2], SPAWN[1]).expect("floor under spawn");
        // A sloped surface; a roof slab at 33413 is above the spawn
        assert!((g - 32804.0).abs() < 1.0, "ground at {g}");
    }

    #[test]
    fn no_floor_far_outside_the_map() {
        let Some(w) = load() else { return };
        assert_eq!(w.ground_at(-1.0e6, -1.0e6, 1.0e6), None);
    }

    /// Walking off the edge of the level, with no floor anywhere below, stops at the edge as at
    /// a wall; walking off a ledge onto a floor below still drops onto it
    #[test]
    fn a_player_walks_off_a_ledge_but_not_off_the_edge_of_the_level() {
        let mut w = CollisionWorld::flat_floor(0.0, 1000.0);
        let mut p = Player::new([0.0, 0.0, 900.0]);
        for _ in 0..120 {
            w.step(&mut p, [0.0, 10.0], 1.0 / 60.0);
        }
        assert!(p.on_ground && p.pos[1] == 0.0 && p.pos[2] <= 1000.0 + 1.0, "{:?}", p.pos);
        // A ledge 90 high (more than a step down) over z = -250 .. -50, open at its far edge
        w.add_ledge(-250.0, 90.0, 300.0, 200.0);
        let mut p = Player::new([0.0, 90.0, -150.0]);
        for _ in 0..60 {
            w.step(&mut p, [0.0, 10.0], 1.0 / 60.0);
        }
        assert!(p.on_ground && p.pos[1] == 0.0 && p.pos[2] > -50.0, "{:?}", p.pos);
    }

    /// A player fell out of rm10: in room 37 the slope's lower floor ends a little short of the
    /// steep face above it, whose foot is 60 up, inside the height a body steps over. Walking at
    /// the face from the lower floor took the player into the slit and under the terrain, where
    /// there is no floor at all, and they fell for ever.
    #[test]
    fn on_rm10_the_player_does_not_walk_into_the_slit_under_room_37s_slope() {
        let path = std::path::Path::new("data/map/rm10/rm10.map");
        if !path.exists() {
            return;
        }
        let w = CollisionWorld::from_map(&crate::map::read(path).unwrap(), Params::default());
        let mut fell = Vec::new();
        for (x, z) in [(37075.0, 34065.0), (37060.0, 34000.0), (37090.0, 33900.0), (37040.0, 33800.0)] {
            for k in 0..8 {
                let a = (135.0 + 15.0 * (k as f32 - 3.5)).to_radians();
                let floor = w.ground_at(x, z, 32600.0).unwrap();
                let mut p = Player::new([x, floor, z]);
                let mut low = floor;
                for _ in 0..240 {
                    w.step(&mut p, [-a.sin() * 7.5, a.cos() * 7.5], 1.0 / 60.0);
                    low = low.min(p.pos[1]);
                }
                if low < floor - 200.0 {
                    fell.push(format!("from ({x}, {z}) heading {:.0}: fell to {low:.0}", a.to_degrees()));
                }
            }
        }
        assert!(fell.is_empty(), "{fell:#?}");
    }

    #[test]
    fn dropped_player_lands_and_stays() {
        let Some(w) = load() else { return };
        let mut p = Player::new(SPAWN);
        for _ in 0..240 {
            w.step(&mut p, [0.0, 0.0], 1.0 / 60.0);
        }
        assert!(p.on_ground);
        assert!((p.pos[1] - 32804.0).abs() < 1.0, "feet at {}", p.pos[1]);
    }

    #[test]
    fn walking_in_every_direction_never_penetrates_walls() {
        let Some(w) = load() else { return };
        for dir in 0..16 {
            let a = dir as f32 / 16.0 * std::f32::consts::TAU;
            let step = [a.cos() * 7.5, a.sin() * 7.5];
            let mut p = grounded(&w);
            for frame in 0..600 {
                w.step(&mut p, step, 1.0 / 60.0);
                assert!(p.pos.iter().all(|v| v.is_finite()));
                let c = w.wall_clearance(&p);
                assert!(c > -1.0, "dir {dir} frame {frame}: penetrating by {c} at {:?}", p.pos);
            }
        }
    }

    #[test]
    fn walls_stop_the_player() {
        let Some(w) = load() else { return };
        // Walk far in a straight line in each direction; at least one run
        // should be stopped well short of the distance an unobstructed walk
        // covers, proving walls are solid.
        let mut stopped = 0;
        for dir in 0..16 {
            let a = dir as f32 / 16.0 * std::f32::consts::TAU;
            let step = [a.cos() * 7.5, a.sin() * 7.5];
            let mut p = grounded(&w);
            let start = p.pos;
            for _ in 0..1000 {
                w.step(&mut p, step, 1.0 / 60.0);
            }
            let traveled = ((p.pos[0] - start[0]).powi(2) + (p.pos[2] - start[2]).powi(2)).sqrt();
            if traveled < 7500.0 * 0.9 {
                stopped += 1;
            }
        }
        assert!(stopped > 0, "no direction was ever blocked");
    }

    fn walk(w: &CollisionWorld, mut p: Player, dir: [f32; 2], frames: u32) -> Player {
        for _ in 0..frames {
            w.step(&mut p, [dir[0] * 7.5, dir[1] * 7.5], 1.0 / 60.0);
        }
        p
    }

    fn xz_dist(a: &Player, b: &Player) -> f32 {
        ((a.pos[0] - b.pos[0]).powi(2) + (a.pos[2] - b.pos[2]).powi(2)).sqrt()
    }

    #[test]
    fn walks_west_across_open_ground_without_falling() {
        let Some(w) = load() else { return };
        let start = grounded(&w);
        let end = walk(&w, start, [-1.0, 0.0], 600);
        assert!(end.on_ground, "fell: feet at {:?}", end.pos);
        assert!(xz_dist(&start, &end) > 4000.0, "only moved {}", xz_dist(&start, &end));
    }

    fn load_rm06() -> Option<CollisionWorld> {
        let path = Path::new("data/map/rm06/rm06.map");
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return None;
        }
        Some(CollisionWorld::from_map(&map::read(path).expect("rm06 loads"), Params::default()))
    }

    /// Standing on rm06's garden path (room 34), by a tree, with a fence 1400 to the north
    fn on_the_garden_path(w: &CollisionWorld, x: f32, z: f32) -> Player {
        let mut p = Player::new([x, 32800.0, z]);
        for _ in 0..240 {
            w.step(&mut p, [0.0, 0.0], 1.0 / 60.0);
        }
        assert!(p.on_ground);
        p
    }

    #[test]
    fn solid_wall_stops_the_player_standing() {
        let Some(w) = load_rm06() else { return };
        let start = on_the_garden_path(&w, 32407.6, 32823.8);
        let end = walk(&w, start, [0.0, 1.0], 600);
        assert!(end.on_ground, "fell: feet at {:?}", end.pos);
        // 600 frames at 7.5 per frame would cover 4500 units if unobstructed; the fence is at z 34207
        assert!(end.pos[2] < 34207.0 - 15.0 && end.pos[2] > 34207.0 - 40.0, "stopped at {:?}", end.pos);
    }

    // The original lets the player through a tree's leaves and branches, which are in a group of
    // faces flagged as no walls, and stops them at the trunk's box, which is never drawn
    #[test]
    fn a_tree_lets_the_player_through_but_not_its_trunk() {
        let Some(w) = load_rm06() else { return };
        let start = on_the_garden_path(&w, 32407.6, 32823.8);
        let end = walk(&w, start, [-1.0, 0.0], 60);
        assert!((xz_dist(&start, &end) - 450.0).abs() < 1.0, "the leaves held the player at {:?}", end.pos);
        // The trunk's box spans x 32285..32309 and z 32733..32761
        let start = on_the_garden_path(&w, 32420.0, 32747.0);
        let end = walk(&w, start, [-1.0, 0.0], 60);
        assert!(end.pos[0] > 32309.0 + 25.0 && end.pos[0] < 32309.0 + 35.0, "stopped at {:?}", end.pos);
    }

    #[test]
    fn stops_at_the_edge_of_the_world() {
        let Some(w) = load() else { return };
        // There is a gap in rm11's floor a few hundred units south of the spawn, with no floor
        // below it: walking at it stops at its edge (it used to fall for ever)
        let start = grounded(&w);
        let end = walk(&w, start, [0.0, 1.0], 120);
        assert!(end.on_ground, "{:?}", end.pos);
        assert!((end.pos[1] - start.pos[1]).abs() < w.params.step_up, "feet at {}", end.pos[1]);
    }

    #[test]
    fn courtyard_zone_from_mission_is_walkable_ground() {
        let Some(w) = load() else { return };
        // Midpoint of ZONE_RM11_COURTYARD in data/mission/RM11_MUL.mis; the
        // mission lists y=32677, which is 10 units above the floor
        let g = w.ground_at(32660.7, 37435.0, 32677.0 + 100.0).expect("floor in courtyard");
        assert!((g - 32667.0).abs() < 1.0, "ground at {g}");
    }

    /// A floor with a wall across it at z = 60, `height` high, and (with `top`) a floor on it
    fn step_world(height: f32, top: bool) -> CollisionWorld {
        let mut w = CollisionWorld::flat_floor(0.0, 500.0);
        if top { w.add_ledge(60.0, height, 200.0, 300.0) } else { w.add_wall(60.0, height, 200.0) }
        w
    }

    fn walk_ahead(w: &CollisionWorld) -> Player {
        let mut p = Player::new([0.0, 0.0, 0.0]);
        p.on_ground = true;
        walk(w, p, [0.0, 1.0], 40)
    }

    fn standing(z: f32) -> Player {
        let mut p = Player::new([0.0, 0.0, z]);
        p.on_ground = true;
        p
    }

    #[test]
    fn a_step_under_the_originals_61_is_walked_up_and_one_over_it_is_not() {
        let up = walk_ahead(&step_world(58.0, true));
        assert!(up.pos[2] > 100.0 && (up.pos[1] - 58.0).abs() < 0.01, "stopped at {:?}", up.pos);
        let stuck = walk_ahead(&step_world(62.0, true));
        assert!(stuck.pos[2] < 60.0 && stuck.pos[1] == 0.0, "went up to {:?}", stuck.pos);
    }

    #[test]
    fn a_wall_at_most_61_high_does_not_block_and_a_62_high_one_does() {
        let through = walk_ahead(&step_world(61.0, false));
        assert!(through.pos[2] > 100.0, "held at {:?}", through.pos);
        let held = walk_ahead(&step_world(62.0, false));
        assert!(held.pos[2] < 60.0, "went through to {:?}", held.pos);
    }

    #[test]
    fn a_fall_gathers_speed_at_the_originals_1960() {
        let w = CollisionWorld::flat_floor(0.0, 500.0);
        let mut p = Player::new([0.0, 1000.0, 0.0]);
        let dt = 1.0 / 60.0;
        for _ in 0..10 {
            w.step(&mut p, [0.0, 0.0], dt);
        }
        // The speed gathers a tick before the feet move on it: 1 + 2 + ... + 10 ticks of it
        let fallen = 1960.0 * dt * dt * 55.0;
        assert!((1000.0 - p.pos[1] - fallen).abs() < 0.01, "feet at {}", p.pos[1]);
        for _ in 0..60 {
            w.step(&mut p, [0.0, 0.0], dt);
        }
        assert!(p.on_ground && p.pos[1] == 0.0);
    }

    #[test]
    fn the_climb_finds_a_ledge_above_a_step_and_within_chest_height() {
        let w = step_world(90.0, true);
        let to = w.climb_target(&standing(30.0), [0.0, 1.0]).expect("a 90-high ledge is climbed");
        assert!((to[1] - 90.0).abs() < 0.01 && to[2] > 60.0 && to[2] < 130.0, "{to:?}");
        // A step is walked, and a ledge over chest height or a bare wall is not for climbing
        assert!(step_world(58.0, true).climb_target(&standing(30.0), [0.0, 1.0]).is_none());
        assert!(step_world(140.0, true).climb_target(&standing(30.0), [0.0, 1.0]).is_none());
        assert!(step_world(90.0, false).climb_target(&standing(30.0), [0.0, 1.0]).is_none());
        // Nothing within a body's reach, or facing away from it
        assert!(w.climb_target(&standing(-80.0), [0.0, 1.0]).is_none());
        assert!(w.climb_target(&standing(30.0), [0.0, -1.0]).is_none());
        // Not from the air
        let mut falling = standing(30.0);
        falling.on_ground = false;
        assert!(w.climb_target(&falling, [0.0, 1.0]).is_none());
    }

    #[test]
    fn the_climb_is_refused_through_a_wall_above_the_ledge_and_under_a_low_ceiling() {
        let mut walled = step_world(90.0, true);
        walled.add_wall(75.0, 300.0, 200.0);
        assert!(walled.climb_target(&standing(30.0), [0.0, 1.0]).is_none());
        // A ceiling 150 over the ledge leaves no room to stand up on it
        let mut low = step_world(90.0, true);
        let tri = |a, b, c| Tri { a, b, c, n: [0.0, -1.0, 0.0], off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 };
        let (a, b, c, d) = ([-200.0, 240.0, 60.0], [200.0, 240.0, 60.0], [200.0, 240.0, 360.0], [-200.0, 240.0, 360.0]);
        low.add_test_tris(vec![tri(a, b, c), tri(a, c, d)]);
        assert!(low.climb_target(&standing(30.0), [0.0, 1.0]).is_none());
    }

    #[test]
    fn the_climb_wants_a_floor_that_can_be_stood_on() {
        let mut w = CollisionWorld::flat_floor(0.0, 500.0);
        w.add_wall(60.0, 90.0, 200.0);
        // A top that slopes up away from the wall at 60 degrees
        let tri = |a, b, c| Tri { a, b, c, n: [0.0, 0.5, -0.866], off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 };
        let (a, b, c, d) = ([-200.0, 90.0, 60.0], [200.0, 90.0, 60.0], [200.0, 300.0, 180.0], [-200.0, 300.0, 180.0]);
        w.add_test_tris(vec![tri(a, b, c), tri(a, c, d)]);
        assert!(w.climb_target(&standing(30.0), [0.0, 1.0]).is_none());
    }

    #[test]
    fn the_ledge_finder_takes_a_floor_two_radii_ahead_within_reach_and_a_clear_sweep() {
        // A floor 72.5 ahead (two radii of 36.25), 157.5 over the feet
        let w = step_world(157.5, true);
        let (floor, h) = w.ledge_ahead([0.0, 0.0, 0.0], [0.0, 1.0], 36.25, 0.0).expect("a ledge");
        assert_eq!((floor, h), (157.5, 157.5));
        // Any floor will do, not only the top of a wall: a floor with no wall under it, 100 high
        let mut free = CollisionWorld::flat_floor(0.0, 500.0);
        let tri = |a, b, c| Tri { a, b, c, n: [0.0, 1.0, 0.0], off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 };
        let (a, b, c, d) = ([-200.0, 100.0, 50.0], [200.0, 100.0, 50.0], [200.0, 100.0, 300.0], [-200.0, 100.0, 300.0]);
        free.add_test_tris(vec![tri(a, c, b), tri(a, d, c)]);
        assert_eq!(free.ledge_ahead([0.0, 0.0, 0.0], [0.0, 1.0], 36.25, 0.0).map(|l| l.1), Some(100.0));
        // The floor is looked for at the spot ahead only: from the side, or facing away, it is not there
        assert!(w.ledge_ahead([0.0, 0.0, 0.0], [0.0, -1.0], 36.25, 0.0).is_none());
        assert!(w.ledge_ahead([0.0, 0.0, -200.0], [0.0, 1.0], 36.25, 0.0).is_none(), "the spot ahead is on the low floor");
        // A wall across the sweep at the ledge's height: refused
        let mut blocked = step_world(157.5, true);
        blocked.add_wall(40.0, 400.0, 200.0);
        assert!(blocked.ledge_ahead([0.0, 0.0, 0.0], [0.0, 1.0], 36.25, 0.0).is_none());
        // A wall no more than a step over the ledge does not stop the sweep
        let mut low = step_world(157.5, true);
        low.add_wall(40.0, 157.5 + 60.0, 200.0);
        assert!(low.ledge_ahead([0.0, 0.0, 0.0], [0.0, 1.0], 36.25, 0.0).is_some());
    }

    #[test]
    fn the_ledge_finder_takes_from_a_step_to_under_175_over_the_feet() {
        let at = |h: f32| step_world(h, true).ledge_ahead([0.0, 0.0, 0.0], [0.0, 1.0], 36.25, 0.0).map(|l| l.1);
        assert_eq!(at(60.9), None);
        // 61 is found and then no band has it: nothing starts (`ledge::Band`)
        assert_eq!(at(61.0), Some(61.0));
        assert_eq!(crate::ledge::Band::of(61.0, false), None);
        assert_eq!(at(174.9), Some(174.9));
        assert_eq!(at(175.0), None);
        assert_eq!(at(180.0), None);
    }

    #[test]
    fn the_ledge_is_measured_from_ten_below_the_feet() {
        let at = |floor: f32| step_world(floor, true).ledge_ahead([0.0, 0.0, 0.0], [0.0, 1.0], 36.25, 10.0).map(|l| l.1);
        // 51 over the feet is 61 over the point, a knee-high ledge; 50 is not
        assert_eq!(at(50.9), None);
        assert_eq!(at(51.0), Some(61.0));
        // The Mint dock: 120 over the feet is 130 over the point
        assert_eq!(at(120.0), Some(130.0));
        // 165 over the feet is 175 over the point: out of reach
        assert_eq!(at(164.9).map(|h| h > 174.8), Some(true));
        assert_eq!(at(165.0), None);
    }

    /// A level's world and the number of its door `name`, as `doors` counts them; None without
    /// the game's data
    fn door_in(map: &str, name: &str) -> Option<(map::Map, CollisionWorld, usize)> {
        let path = Path::new(map);
        if !path.exists() {
            eprintln!("skipping: {} not found", path.display());
            return None;
        }
        let level = map::read(path).expect("the level loads");
        let world = CollisionWorld::from_map(&level, Params::default());
        let i = world.doors().position(|d| d.name == name).unwrap_or_else(|| panic!("{map}: no door {name}"));
        Some((level, world, i))
    }

    /// What a bullet strikes first on a ray at the middle of door `i`'s shut leaf from `back` off
    /// its face: from the side where it strikes the leaf, if either does
    fn at_leaf(world: &CollisionWorld, i: usize, back: f32) -> Option<RayHit> {
        let d = world.doors().nth(i).unwrap().clone();
        let (c, n) = (d.center(0.0), d.normal());
        let mut first = None;
        for side in [1.0, -1.0] {
            let eye = [c[0] - n[0] * back * side, c[1], c[2] - n[2] * back * side];
            let dir = [n[0] * side, n[1] * side, n[2] * side];
            let hit = world.bullet_hit(eye, dir, 2.0 * back);
            if hit.is_some_and(|h| h.door == Some(i)) {
                return hit;
            }
            first.get_or_insert(hit);
        }
        first.flatten()
    }

    // One door of each penetration type in the game's levels (the first of each in the census,
    // door::tests::door_census): each is struck as a door, and has its type's resistance
    #[test]
    fn a_door_of_each_penetration_type_is_struck_with_its_resistance() {
        let doors = [
            ("data/map/bt07/BT07.map", "101_dooroak02", 0.0),
            ("data/map/Cl03/cl03.map", "601_door1", 800.0),
            ("data/map/Cl02/cl02.map", "112_doormain01", 325.0),
            ("data/map/BT02/bt02.map", "102_door02", 400.0),
            ("data/map/BT02/bt02.map", "105_door02", 300.0),
            ("data/map/CL08/cl08.map", "02_door2", 1000.0),
            ("data/map/cl04/cl04.map", "03_door01", 500.0),
            ("data/map/ZM02/zm02.map", "01_doorfront", 400.0),
        ];
        for (map, name, resistance) in doors {
            let Some((_, world, i)) = door_in(map, name) else { continue };
            assert_eq!(world.doors().nth(i).unwrap().resistance, resistance, "{map} {name}");
            let hit = at_leaf(&world, i, 60.0);
            assert_eq!(hit.and_then(|h| h.door), Some(i), "{map} {name}: {hit:?}");
        }
        // solidThinMetal: BT03's glass door, which has no body for rays (below)
        if let Some((_, world, i)) = door_in("data/map/BT03/BT03.map", "408_doorglass1") {
            assert_eq!(world.doors().nth(i).unwrap().resistance, 700.0);
        }
    }

    // BT03's glass doors are "none" to rays: bullets and sight go through them shut, while the
    // body is still stopped
    #[test]
    fn a_door_with_no_ray_body_lets_bullets_and_sight_through() {
        let Some((_, world, i)) = door_in("data/map/BT03/BT03.map", "408_doorglass1") else { return };
        let d = world.doors().nth(i).unwrap().clone();
        assert_eq!(d.ray_body, crate::door::RayBody::None);
        let hit = at_leaf(&world, i, 60.0);
        assert_ne!(hit.and_then(|h| h.door), Some(i), "{hit:?}");
        let (c, n) = (d.center(0.0), d.normal());
        let eye = [c[0] - n[0] * 60.0, c[1], c[2] - n[2] * 60.0];
        assert!(world.sight_hit_in(eye, n, 120.0, &d.rooms).is_none_or(|h| h.door != Some(i)));
        let feet = [c[0], c[1] - 60.0, c[2]];
        assert!(world.door_clearance(&Player::new(feet), i) < 0.0, "the leaf still stops the body");
    }

    /// Rounds, eyes and blasts go between the bars of the Mint's gallery railing, a grenade does not; a recording made
    /// before the rule keeps it solid
    #[test]
    fn rounds_go_through_the_mints_railing() {
        if crate::test_data_missing() {
            return;
        }
        let Ok(level) = crate::map::read(std::path::Path::new("data/map/mint/mint.map")) else { return };
        let mut world = CollisionWorld::from_map(&level, Params::default());
        let (from, way) = ([30180.0, 32917.0, 31136.0], [0.779_f32, 0.342, -0.525]);
        let dir = scale(way, 1.0 / dot(way, way).sqrt());
        let railing = |w: &CollisionWorld, through: u8| {
            w.nearest(from, dir, 3000.0, through, false).and_then(|(_, i)| level.materials.materials.get(w.tris[i].material))
                .is_some_and(|m| m.filename.eq_ignore_ascii_case("09_atrium_rail.tga"))
        };
        assert!(world.rail_gaps, "on in a level that has one");
        assert_eq!([BULLETS, BLASTS, GRENADES].map(|t| railing(&world, t)), [false, false, true]);
        world.rail_gaps = false;
        assert_eq!([BULLETS, BLASTS, GRENADES].map(|t| railing(&world, t)), [true, true, true]);
    }

    // BT02's paper doors are boxes to rays: their texture's gunpass plays no part
    #[test]
    fn a_box_door_ignores_its_textures_gunpass() {
        let Some((level, world, i)) = door_in("data/map/BT02/bt02.map", "415_door04") else { return };
        let hit = at_leaf(&world, i, 60.0).expect("the leaf");
        assert_eq!(hit.door, Some(i));
        let material = hit.material.expect("its material");
        assert!(level.materials.materials[material].filename.eq_ignore_ascii_case("sp10f_door_pagode.tga"), "{}", level.materials.materials[material].filename);
        assert_ne!(world.passes[material] & BULLETS, 0, "the texture is gunpass");
    }

    // A polygon door's faces let through what their texture does: made gunpass, the leaf passes
    // bullets, which a box door would stop
    #[test]
    fn a_polygon_door_lets_through_what_its_texture_does() {
        let Some((_, mut world, i)) = door_in("data/map/cl04/cl04.map", "03_door01") else { return };
        assert_eq!(world.doors[i].door.ray_body, crate::door::RayBody::Polygon);
        let range = world.doors[i].range.clone();
        let texture = world.passes.get(world.tris[range.start].material).copied().unwrap_or(0);
        assert_eq!(world.door_passes(range.start) & BULLETS, texture & BULLETS);
        for t in &mut world.tris[range.clone()] {
            t.passes = BULLETS;
        }
        assert_ne!(at_leaf(&world, i, 60.0).and_then(|h| h.door), Some(i));
        world.doors[i].door.ray_body = crate::door::RayBody::Box;
        assert_eq!(at_leaf(&world, i, 60.0).and_then(|h| h.door), Some(i));
    }

    // While a bullet flies on from a leaf it went through, the leaf does not stop it again
    #[test]
    fn a_leaf_switched_off_for_rays_lets_them_through_and_back_on_stops_them() {
        let Some((_, mut world, i)) = door_in("data/map/BT02/bt02.map", "415_door04") else { return };
        world.set_door_ray(i, false);
        assert_ne!(at_leaf(&world, i, 60.0).and_then(|h| h.door), Some(i));
        world.set_door_ray(i, true);
        assert_eq!(at_leaf(&world, i, 60.0).and_then(|h| h.door), Some(i));
    }

    // A body whose cylinder a box cuts (a terrorist left inside a crate) is named with the faces
    // it overlaps; one that stands clear, beside a wall or on a floor, overlaps nothing
    #[test]
    fn a_body_inside_a_box_overlaps_its_faces_and_a_clear_one_none() {
        let world = CollisionWorld::floor_with_boxes(0.0, 2000.0, &[([-150.0, 0.0, -150.0], [150.0, 120.0, 150.0])]);
        let (radius, height) = (25.0, 180.0);
        // 2 units inside the box's front face
        let inside = world.body_overlap([0.0, 0.0, 148.0], height, radius);
        assert!(!inside.is_empty(), "a body 2 units inside the face overlaps it");
        assert!(inside.iter().all(|f| f.gap < radius), "{inside:?}");
        // Standing on the floor, far from the box
        assert!(world.body_overlap([800.0, 0.0, 800.0], height, radius).is_empty());
        // Beside the box, its side 2 units beyond the body's radius
        assert!(world.body_overlap([0.0, 0.0, 150.0 + radius + 2.0], height, radius).is_empty());
    }

    // A crate in a room the current solid set leaves out still counts: its faces are named and
    // marked culled, the way the walk-through happens (review C1)
    #[test]
    fn a_body_inside_a_crate_of_a_culled_room_is_still_found_and_marked_culled() {
        let mut world = CollisionWorld::floor_with_room_boxes(0.0, 2000.0, &[([-150.0, 0.0, -150.0], [150.0, 120.0, 150.0], Some(42))]);
        world.set_active_rooms(Some(&[1]));
        let faces = world.body_overlap([0.0, 0.0, 148.0], 180.0, 30.0);
        assert!(!faces.is_empty());
        assert!(faces.iter().all(|f| f.culled && f.room == Some(42)), "{faces:?}");
        world.set_active_rooms(None);
        assert!(world.body_overlap([0.0, 0.0, 148.0], 180.0, 30.0).iter().all(|f| !f.culled));
    }

    // The body is a cylinder from step height to its top: a thin face cutting it between two
    // heights is found, a face above the head or a riser a body steps over is not (review I1)
    #[test]
    fn the_body_cylinder_is_tested_exactly_between_step_height_and_its_top() {
        let tri = |a, b, c| Tri { a, b, c, n: [1.0, 0.0, 0.0], off: false, ajar: false, hidden: false, material: usize::MAX, room: NO_ROOM, wall: true, ray: true, passes: 0 };
        let band = |x: f32, y0: f32, y1: f32| vec![tri([x, y0, -50.0], [x, y0, 50.0], [x, y1, 50.0]), tri([x, y0, -50.0], [x, y1, 50.0], [x, y1, -50.0])];
        let mut thin = CollisionWorld::flat_floor(0.0, 2000.0);
        thin.add_test_tris(band(29.9, 64.0, 66.0));
        assert_eq!(thin.body_overlap([0.0; 3], 180.0, 30.0).len(), 2, "a thin band at 29.9 cuts a body of radius 30");
        let mut above = CollisionWorld::flat_floor(0.0, 2000.0);
        above.add_test_tris(band(0.0, 200.0, 220.0));
        assert!(above.body_overlap([0.0; 3], 180.0, 30.0).is_empty(), "a face above the head is not in the body");
        let mut riser = CollisionWorld::flat_floor(0.0, 2000.0);
        riser.add_wall(10.0, 50.0, 100.0);
        assert!(riser.body_overlap([0.0; 3], 180.0, 30.0).is_empty(), "a riser lower than a step is stepped over");
    }

    #[test]
    fn eyes_rise_and_sink_at_one_speed_between_the_originals_heights() {
        let mut world = step_world(0.0, false);
        let old = *world.params();
        assert_eq!((old.eye_of(false, 40.0), old.eye_of(true, 0.0), old.step_eye(9.0, true, false, 0.5)), (165.0, 110.0, 0.0), "without the rule as before");
        world.set_eye_heights(true);
        let p = *world.params();
        let eye = |drop: f32| p.eye_of(false, drop);
        assert_eq!((p.eye(false), p.eye(true), eye(0.0)), (150.0, 75.0, 150.0));
        // Down in a second, and no further
        assert_eq!(eye(p.step_eye(0.0, true, false, 0.5)), 112.5);
        assert_eq!(eye(p.step_eye(0.0, true, false, 1.5)), 75.0);
        // On the move no lower than 90, which he is at as soon as he sets off
        assert_eq!(eye(p.step_eye(0.0, true, true, 1.5)), 90.0);
        assert_eq!(eye(p.step_eye(75.0, true, true, 0.01)), 90.0);
        // And up again
        assert_eq!(eye(p.step_eye(75.0, false, false, 0.5)), 112.5);
        assert_eq!(eye(p.step_eye(75.0, false, true, 2.0)), 150.0);
        world.set_eye_heights(false);
        assert_eq!(format!("{:?}", world.params()), format!("{old:?}"));
    }
}

#[cfg(test)]
mod object_tests {
    use super::*;

    /// The corners and faces of the box `lo`..`hi` as an object's
    fn corners(lo: V3, hi: V3) -> [V3; 8] {
        std::array::from_fn(|k| [if k & 1 != 0 { hi[0] } else { lo[0] }, if k & 2 != 0 { hi[1] } else { lo[1] }, if k & 4 != 0 { hi[2] } else { lo[2] }])
    }

    fn faces(lo: V3, hi: V3) -> Vec<ObjectFace> {
        box_faces(lo, hi).into_iter().map(|[a, b, c]| {
            // Turned outward, as an object's faces are
            let n = cross(sub(b, a), sub(c, a));
            let out = if dot(n, sub(a, scale(add(lo, hi), 0.5))) < 0.0 { -1.0 } else { 1.0 };
            ObjectFace { corners: [a, b, c], normal: scale(n, out / len(n)), material: usize::MAX }
        }).collect()
    }

    fn body(lo: V3, hi: V3, shields: bool) -> ObjectBody {
        ObjectBody { room: None, ray: [faces(lo, hi), Vec::new()], one_sided: false, walk: [Some(corners(lo, hi)), None], way: Vec::new(), shields: [shields, false] }
    }

    fn world(bodies: Vec<ObjectBody>) -> CollisionWorld {
        let mut w = CollisionWorld::flat_floor(0.0, 3000.0);
        w.add_objects(bodies);
        w
    }

    /// Walks a man 400 along +z from the origin
    fn walked(w: &CollisionWorld) -> V3 {
        let mut p = Player { on_ground: true, ..Player::new([0.0; 3]) };
        for _ in 0..80 {
            w.step(&mut p, [0.0, 5.0], 1.0 / 60.0);
        }
        p.pos
    }

    #[test]
    fn a_fallen_objects_faces_are_looked_at_again_though_its_room_counts_as_before() {
        // Room 2 in part: what is under 150 only
        let part = SolidRoom { room: 2, keep: vec![[0.0, -1.0, 0.0, 150.0]], cut: Vec::new(), holes: Vec::new() };
        let mut w = world(vec![ObjectBody { room: Some(2), ..body([-50.0, 200.0, 200.0], [50.0, 240.0, 240.0], false) }]);
        w.set_solid_rooms(Some(&[part.clone()]));
        let hidden = |w: &CollisionWorld| w.tris.iter().filter(|t| t.room == 2).map(|t| t.hidden).collect::<Vec<_>>();
        assert!(!hidden(&w).is_empty() && hidden(&w).iter().all(|&h| h));
        w.move_object(0, -200.0);
        w.set_solid_rooms(Some(&[part, SolidRoom::whole(3)]));
        assert!(hidden(&w).iter().all(|&h| !h), "{:?}", hidden(&w));
    }

    #[test]
    fn a_man_is_kept_off_an_object_at_his_radius_and_a_half_however_low_it_is() {
        let radius = Params::default().radius;
        for height in [20.0, 100.0] {
            let w = world(vec![body([-100.0, 0.0, 200.0], [100.0, height, 240.0], false)]);
            assert!((walked(&w)[2] - (200.0 - radius - 0.5)).abs() < 0.6, "{height}: {:?}", walked(&w));
        }
    }

    #[test]
    fn one_over_his_head_or_destroyed_does_not_stop_him_and_a_broken_one_stands_as_its_own() {
        let high = world(vec![body([-100.0, 500.0, 200.0], [100.0, 600.0, 240.0], false)]);
        assert!(walked(&high)[2] > 390.0);
        let mut w = world(vec![body([-100.0, 0.0, 200.0], [100.0, 100.0, 240.0], false)]);
        w.set_object_stage(0, GONE);
        assert!(walked(&w)[2] > 390.0);
        assert!(w.bullet_hit([0.0, 50.0, 0.0], [0.0, 0.0, 1.0], 1000.0).is_none());
    }

    #[test]
    fn rays_meet_it_and_say_which_and_only_a_shielding_one_stops_a_blast() {
        for (shields, stopped) in [(true, Some(200.0)), (false, None)] {
            let w = world(vec![body([-100.0, 0.0, 200.0], [100.0, 100.0, 240.0], shields)]);
            let hit = w.bullet_hit([0.0, 50.0, 0.0], [0.0, 0.0, 1.0], 1000.0).unwrap();
            assert_eq!((hit.dist, hit.thing, hit.object), (200.0, Some(0), true));
            assert_eq!(w.blast_line([0.0, 50.0, 0.0], [0.0, 0.0, 1.0], 1000.0, None, &|_| false), stopped);
        }
    }

    #[test]
    fn a_bullet_going_on_through_an_object_does_not_meet_it_again() {
        let mut w = world(vec![body([-100.0, 0.0, 200.0], [100.0, 100.0, 240.0], false), body([-100.0, 0.0, 300.0], [100.0, 100.0, 340.0], false)]);
        w.set_object_ray(0, false);
        assert_eq!(w.bullet_hit([0.0, 50.0, 0.0], [0.0, 0.0, 1.0], 1000.0).map(|h| h.thing), Some(Some(1)));
        w.set_object_ray(0, true);
        assert_eq!(w.bullet_hit([0.0, 50.0, 0.0], [0.0, 0.0, 1.0], 1000.0).map(|h| h.thing), Some(Some(0)));
    }

    #[test]
    fn only_the_walking_test_takes_the_way_edges_and_only_those_over_a_step() {
        let edge = |height: f32| {
            let (a, b, c, d) = ([-100.0, 0.0, 200.0], [100.0, 0.0, 200.0], [100.0, height, 200.0], [-100.0, height, 200.0]);
            let face = |corners| ObjectFace { corners, normal: [0.0, 0.0, -1.0], material: usize::MAX };
            ObjectBody { room: None, ray: Default::default(), one_sided: false, walk: [None, None], way: vec![face([a, c, b]), face([a, d, c])], shields: [false; 2] }
        };
        let end = |w: &CollisionWorld| w.mover_push([0.0, 0.0, 0.0], [0.0, 0.0, 190.0], 36.25, 158.0);
        assert!(end(&world(vec![edge(100.0)])).is_some());
        assert!(end(&world(vec![edge(40.0)])).is_none());
        assert!(walked(&world(vec![edge(100.0)]))[2] > 390.0, "a man walking is not held by the edges");
    }
}
