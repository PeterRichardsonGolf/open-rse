//! The PLAN page's map: a 3D camera over the level's outlines, with the teams' routes and
//! waypoints drawn on it. The flat map is the same scene squashed in height; the 3D view raises
//! the height back (see `Camera::three_d`).
//!
//! The camera sits at the target plus the distance along a direction given by the yaw and the
//! pitch; the mission file's "Plan map info" gives its first distance, its nearest and farthest
//! and its first rotation. Zoom, pan, rotate and tilt run at rates that start low and grow once a
//! button has been held a second; a change of centre or floor glides the target in 0.2 s.
//! The numbers are the original's constants; the camera's far/near/field of view are the
//! widget's own (far 20000, near 40, 45 degrees).

use super::plan_doorway::{self, Doorway};
use super::plan_stairs;
use super::tables::{Rgb, Tables};
use super::Draw;


/// The widget's frame on the page's grid (x, y, w, h), measured from the original's shot; the
/// camera looks over this inset by one pixel (its code says two, from the widget's own edge)
pub const FRAME: [f32; 4] = [184.0, 42.0, 433.0, 279.0];

/// The camera's near and far planes and its vertical field of view, in degrees
pub const NEAR: f32 = 40.0;
pub const FAR: f32 = 20000.0;
pub const FOV: f32 = 45.0;

/// Zoom: units a second, at first; after `HOLD_RAMP` seconds held it grows by `ZOOM_GROW` a
/// second up to `ZOOM_MAX`
pub const ZOOM_START: f32 = 500.0;
pub const ZOOM_GROW: f32 = 160.0;
pub const ZOOM_MAX: f32 = 1000.0;
/// Pan: the same, times the distance over the nearest distance
pub const PAN_START: f32 = 600.0;
pub const PAN_GROW: f32 = 120.0;
pub const PAN_MAX: f32 = 1200.0;
/// Rotate: radians a second, growing by 5 degrees a second a second
pub const ROTATE_START: f32 = 0.785;
pub const ROTATE_GROW: f32 = 5.0 * std::f32::consts::PI / 180.0;
pub const ROTATE_MAX: f32 = 1.57;
/// How long a button is held before its rate grows, in seconds
pub const HOLD_RAMP: f32 = 1.0;
/// The pitch to begin with (15 degrees), its limits (1 and 60 degrees) and the tilt's rate
pub const PITCH_START: f32 = std::f32::consts::PI / 12.0;
pub const PITCH_MIN: f32 = std::f32::consts::PI / 180.0;
pub const PITCH_MAX: f32 = std::f32::consts::PI / 3.0;
pub const TILT_RATE: f32 = 5.0;
/// How near the frame's edge a new waypoint's marker glides the view to it: pixels at the sides,
/// and at the top and bottom
pub const EDGE_BAND: [f32; 2] = [45.0, 30.0];
/// A change of centre or floor takes this long, in seconds
pub const GLIDE: f32 = 0.2;
/// Seconds between consecutive waypoints while the map's play button runs
pub const PLAY_STEP: f32 = 1.0;
/// The selected waypoint's blink: shown for this long, then hidden for this long, in real time
pub const BLINK_MS: u64 = 500;
/// The flat map's height scale, the 3D view's, and the change a second between them
pub const FLAT_SCALE: f32 = 0.01;
pub const SOLID_SCALE: f32 = 1.0;
pub const SCALE_RATE: f32 = 0.5;

/// What the mission file says of the map ("Plan map info"): distances in cm, angles in degrees
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapInfo {
    pub zoom: f32,
    pub min: f32,
    pub max: f32,
    pub rotation: f32,
    pub north: f32,
}

impl Default for MapInfo {
    fn default() -> MapInfo {
        // Used only when a mission has no such lines: cl01's numbers
        MapInfo { zoom: 2000.0, min: 500.0, max: 4000.0, rotation: 0.0, north: 0.0 }
    }
}

/// The numbers under the "Plan map info" comment of a mission file: the first five values, a
/// comment after `//` dropped
pub fn parse_info(text: &str) -> Option<MapInfo> {
    let mut lines = text.lines().skip_while(|l| !l.contains("Plan map info")).skip(1)
        .map(|l| l.split("//").next().unwrap_or("").trim().to_string()).filter(|l| !l.is_empty());
    let mut n = || lines.next()?.split_whitespace().next()?.parse::<f32>().ok();
    Some(MapInfo { zoom: n()?, min: n()?, max: n()?, rotation: n()?, north: n()? })
}

/// The buttons the camera follows while they are held
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub zoom_in: bool,
    pub zoom_out: bool,
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub turn_left: bool,
    pub turn_right: bool,
    pub tilt_up: bool,
    pub tilt_down: bool,
}

/// The planning camera
#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    pub target: [f32; 3],
    /// Radians, wrapped to 0..2 pi
    pub yaw: f32,
    pub distance: f32,
    /// Radians off straight down
    pub pitch: f32,
    pub min: f32,
    pub max: f32,
    /// How much the scene's heights count: the flat map's, the 3D view's, or between them
    pub height_scale: f32,
    /// The shown floor's height: the 3D view squashes about it
    pub pivot: f32,
    /// The 3D view's button is latched
    pub want_3d: bool,
    /// The 3D view is painted (the flat map is not painted while this is off), and clicks on the
    /// map are ignored
    pub three_d: bool,
    glide: Option<([f32; 3], [f32; 3], f32)>,
    zoom_held: f32,
    pan_held: f32,
    turn_held: f32,
}

/// A rate that starts at `start`, and after `HOLD_RAMP` seconds held grows by `grow` a second to `max`
pub fn ramp(held: f32, start: f32, grow: f32, max: f32) -> f32 {
    if held >= HOLD_RAMP { (start + grow * (held - HOLD_RAMP)).min(max) } else { start }
}

impl Camera {
    pub fn new(info: &MapInfo, target: [f32; 3]) -> Camera {
        Camera {
            target,
            yaw: info.rotation.to_radians().rem_euclid(std::f32::consts::TAU),
            distance: info.zoom.clamp(info.min, info.max.max(info.min)),
            pitch: PITCH_START,
            min: info.min,
            max: info.max,
            height_scale: FLAT_SCALE,
            pivot: target[1],
            want_3d: false,
            three_d: false,
            glide: None,
            zoom_held: 0.0,
            pan_held: 0.0,
            turn_held: 0.0,
        }
    }

    /// Where the camera is, and the point it looks at: the target plus the distance along the
    /// direction (0, cos pitch, -sin pitch) turned about the height axis by the yaw
    pub fn eye(&self) -> ([f32; 3], [f32; 3]) {
        let t = self.target;
        let (sp, cp) = self.pitch.sin_cos();
        let (sy, cy) = self.yaw.sin_cos();
        ([t[0] + self.distance * sp * sy, t[1] + self.distance * cp, t[2] - self.distance * sp * cy], t)
    }

    /// A point as the paint sees it: the flat map's paint keeps true heights; the 3D paint
    /// squashes the heights about the shown floor's (`pivot`) by the height scale
    fn seen(&self, p: [f32; 3]) -> [f32; 3] {
        if self.three_d { [p[0], self.pivot + (p[1] - self.pivot) * self.height_scale, p[2]] } else { p }
    }

    /// One frame of `dt` seconds with these buttons held
    pub fn step(&mut self, dt: f32, held: Held) {
        // The centring glide moves first and what is held applies in the same frame: a pan does not
        // end the glide, which goes on by its own distance and leaves the view where the pan took it
        if let Some((from, to, t)) = self.glide.as_mut() {
            let before = (*t / GLIDE).min(1.0);
            *t += dt;
            let k = (*t / GLIDE).min(1.0);
            for i in 0..3 {
                self.target[i] += (to[i] - from[i]) * (k - before);
            }
            if *t >= GLIDE {
                self.glide = None;
            }
        }
        let grow = |h: &mut f32, on: bool| if on { *h += dt } else { *h = 0.0 };
        grow(&mut self.zoom_held, held.zoom_in || held.zoom_out);
        grow(&mut self.pan_held, held.forward || held.back || held.left || held.right);
        grow(&mut self.turn_held, held.turn_left || held.turn_right);
        if held.zoom_in != held.zoom_out {
            let rate = ramp(self.zoom_held, ZOOM_START, ZOOM_GROW, ZOOM_MAX);
            let by = if held.zoom_in { -rate } else { rate } * dt;
            self.distance = (self.distance + by).clamp(self.min, self.max.max(self.min));
        }
        let (fwd, side) = (f32::from(held.forward) - f32::from(held.back), f32::from(held.right) - f32::from(held.left));
        if fwd != 0.0 || side != 0.0 {
            // In the yaw frame: forward is from the camera toward the target
            let rate = ramp(self.pan_held, PAN_START, PAN_GROW, PAN_MAX) * self.distance / self.min.max(1.0) * dt;
            let (sy, cy) = self.yaw.sin_cos();
            let ahead = [-sy, cy];
            let right = [cy, sy];
            self.target[0] += (ahead[0] * fwd + right[0] * side) * rate;
            self.target[2] += (ahead[1] * fwd + right[1] * side) * rate;
        }
        if held.turn_left != held.turn_right {
            let rate = ramp(self.turn_held, ROTATE_START, ROTATE_GROW, ROTATE_MAX) * dt;
            self.yaw = (self.yaw + if held.turn_right { rate } else { -rate }).rem_euclid(std::f32::consts::TAU);
        }
        if held.tilt_up != held.tilt_down {
            let by = TILT_RATE * dt;
            self.pitch = (self.pitch + if held.tilt_up { -by } else { by }).clamp(PITCH_MIN, PITCH_MAX);
        }
        // The height scale goes to the 3D view's or back to the flat map's, and the flat map is
        // painted again once it is back
        let goal = if self.want_3d { SOLID_SCALE } else { FLAT_SCALE };
        let step = SCALE_RATE * dt;
        self.height_scale = if self.height_scale < goal { (self.height_scale + step).min(goal) } else { (self.height_scale - step).max(goal) };
        if !self.want_3d && self.height_scale <= FLAT_SCALE {
            self.three_d = false;
        }
    }

    /// The 3D view's button: on raises the height scale and paints the 3D view; off lowers it
    pub fn set_3d(&mut self, on: bool) {
        self.want_3d = on;
        if on {
            self.three_d = true;
        }
    }

    /// Put the target at a point at once, a glide under way given up (the proofs' own view)
    pub fn set_target(&mut self, to: [f32; 3]) {
        self.target = to;
        self.glide = None;
    }

    /// Glide the target to a point (a centre or a floor change)
    pub fn glide_to(&mut self, to: [f32; 3]) {
        self.glide = Some((self.target, to, 0.0));
    }

    /// The pixel of a world point in `rect`, with the depth; None behind the near plane
    pub fn project(&self, rect: [f32; 4], p: [f32; 3]) -> Option<([f32; 2], f32)> {
        let (eye, at) = self.eye();
        let fwd = norm(sub(at, eye));
        let right = norm(cross([0.0, 1.0, 0.0], fwd));
        let up = cross(fwd, right);
        let v = sub(self.seen(p), eye);
        let depth = dot(v, fwd);
        if depth < NEAR {
            return None;
        }
        let th = (FOV.to_radians() / 2.0).tan();
        let aspect = rect[2] / rect[3];
        let (nx, ny) = (dot(v, right) / depth / (th * aspect), dot(v, up) / depth / th);
        Some(([rect[0] + (nx + 1.0) * 0.5 * rect[2], rect[1] + (1.0 - ny) * 0.5 * rect[3]], depth))
    }

    /// The matrix (column major) that takes a point of the level to GL's clip space over `rect`
    /// as `project` places it, heights squashed as the paint sees them: the 3D view's rooms are
    /// drawn through it, so they meet the outlines and markers drawn by `project`
    pub fn clip_matrix(&self, rect: [f32; 4]) -> [f32; 16] {
        let (eye, at) = self.eye();
        let fwd = norm(sub(at, eye));
        let right = norm(cross([0.0, 1.0, 0.0], fwd));
        let up = cross(fwd, right);
        let th = (FOV.to_radians() / 2.0).tan();
        let aspect = rect[2] / rect[3];
        let far = FAR.max(self.max * 2.0);
        let (a, b) = ((far + NEAR) / (far - NEAR), -2.0 * far * NEAR / (far - NEAR));
        // The squash: y' = pivot + (y - pivot) h
        let h = if self.three_d { self.height_scale } else { 1.0 };
        let lift = if self.three_d { self.pivot * (1.0 - h) } else { 0.0 };
        // One row of the view: its coefficients on x, y, z and its constant, scaled by k
        let row = |r: [f32; 3], k: f32, add: f32| -> [f32; 4] {
            [r[0] * k, r[1] * h * k, r[2] * k, (r[1] * lift - dot(r, eye)) * k + add]
        };
        let rows = [row(right, 1.0 / (th * aspect), 0.0), row(up, 1.0 / th, 0.0), row(fwd, a, b), row(fwd, 1.0, 0.0)];
        std::array::from_fn(|i| rows[i % 4][i / 4])
    }

    /// The ray through a pixel of `rect`, as the paint sees the scene: where it starts and its
    /// direction
    pub fn ray(&self, rect: [f32; 4], px: [f32; 2]) -> ([f32; 3], [f32; 3]) {
        let (eye, at) = self.eye();
        let fwd = norm(sub(at, eye));
        let right = norm(cross([0.0, 1.0, 0.0], fwd));
        let up = cross(fwd, right);
        let th = (FOV.to_radians() / 2.0).tan();
        let aspect = rect[2] / rect[3];
        let nx = (px[0] - rect[0]) / rect[2] * 2.0 - 1.0;
        let ny = 1.0 - (px[1] - rect[1]) / rect[3] * 2.0;
        let dir = [0, 1, 2].map(|i| fwd[i] + right[i] * nx * th * aspect + up[i] * ny * th);
        (eye, norm(dir))
    }

    /// The part of a world line in front of the near plane, as pixels
    pub fn line(&self, rect: [f32; 4], a: [f32; 3], b: [f32; 3]) -> Option<([f32; 2], [f32; 2])> {
        let (eye, at) = self.eye();
        let fwd = norm(sub(at, eye));
        let depth = |p: [f32; 3]| dot(sub(self.seen(p), eye), fwd);
        let (da, db) = (depth(a), depth(b));
        if da < NEAR && db < NEAR {
            return None;
        }
        let cut = |from: [f32; 3], to: [f32; 3], df: f32, dt: f32| {
            let k = (NEAR - df) / (dt - df);
            [0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * k)
        };
        let a2 = if da < NEAR { cut(a, b, da, db) } else { a };
        let b2 = if db < NEAR { cut(b, a, db, da) } else { b };
        Some((self.project(rect, a2)?.0, self.project(rect, b2)?.0))
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt().max(1e-6);
    [a[0] / l, a[1] / l, a[2] / l]
}

pub use crate::map_view::{FloorPlan, RoomPlan};

pub(super) type V3 = [f32; 3];

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// The floor (by place among `heights`) a height is on: the highest one at or just under it, else the lowest
pub fn floor_of(heights: impl Iterator<Item = f32> + Clone, y: f32) -> Option<usize> {
    let by_height = |a: &(usize, f32), b: &(usize, f32)| a.1.total_cmp(&b.1);
    let floors = || heights.clone().enumerate();
    floors().filter(|(_, h)| *h <= y + 60.0).max_by(by_height).or_else(|| floors().min_by(by_height)).map(|(i, _)| i)
}

/// One planning level of the map's list: its number, its floor height and its rooms (by place in
/// `Scene::rooms`, in the list's order; a name no room has is skipped)
#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    pub key: f32,
    pub height: f32,
    pub rooms: Vec<usize>,
}

/// An insertion or extraction zone: a flat box drawn on one level (by place in `Scene::levels`), or on none when no
/// floor lies under its centre; it counts for the first-waypoint test on every floor either way
#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub level: Option<usize>,
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl Zone {
    pub fn centre(&self) -> [f32; 2] {
        [(self.min[0] + self.max[0]) / 2.0, (self.min[1] + self.max[1]) / 2.0]
    }
}

/// What the map draws, read from the level and the mission: every room's floors, the planning
/// levels in the file's order, the mission's zones
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub rooms: Vec<RoomPlan>,
    pub levels: Vec<Level>,
    pub insertions: Vec<Zone>,
    pub extraction: Option<Zone>,
    /// The mission's first insertion box, in the mission's order
    pub first_insertion: Option<Zone>,
    /// The rooms the level's file keeps out of the 3D view of a level, by place in `rooms`, with that level's number
    pub not_in_3d: Vec<(usize, f32)>,
}

impl Scene {
    /// The levels as the map file lists them, (number, height, room names), over `rooms`
    pub fn new(rooms: Vec<RoomPlan>, listed: &[(f32, f32, Vec<String>)]) -> Scene {
        let levels = listed.iter().map(|(key, height, names)| Level {
            key: *key,
            height: *height,
            rooms: names.iter().filter_map(|n| rooms.iter().position(|r| r.name == *n)).collect(),
        }).collect();
        Scene { rooms, levels, insertions: Vec::new(), extraction: None, first_insertion: None, not_in_3d: Vec::new() }
    }

    /// The floor of the level at place `shown` in the list that the ray from `eye` along `dir` meets, the highest
    /// one hit winning, a floor no box holds (`FloorPlan::beyond`) only where no other is hit; `seen` is where a point of
    /// the level is painted (the flat map squashes heights)
    pub fn floor_hit(&self, shown: usize, eye: V3, dir: V3, seen: impl Fn(V3) -> V3) -> Option<V3> {
        let level = self.levels.get(shown)?;
        let mut best: Option<(bool, V3)> = None;
        for f in level.rooms.iter().flat_map(|&r| self.rooms[r].floors.iter()).filter(|f| same(f.level, level.key)) {
            for tri in &f.tris {
                let [a, b, c] = tri.map(|p| seen(p));
                // Moller-Trumbore, in the seen space; the hit is the same mix of the true corners
                let (e1, e2) = (sub(b, a), sub(c, a));
                let h = cross(dir, e2);
                let det = dot(e1, h);
                if det.abs() < 1e-9 {
                    continue;
                }
                let s = sub(eye, a);
                let u = dot(s, h) / det;
                let q = cross(s, e1);
                let v = dot(dir, q) / det;
                if !(0.0..=1.0).contains(&u) || v < 0.0 || u + v > 1.0 || dot(e2, q) / det < 0.0 {
                    continue;
                }
                let hit = [0, 1, 2].map(|i| tri[0][i] + (tri[1][i] - tri[0][i]) * u + (tri[2][i] - tri[0][i]) * v);
                let held = !f.beyond.contains(tri);
                if best.is_none_or(|(h, b)| (held, hit[1]) > (h, b[1])) {
                    best = Some((held, hit));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// The place of the level with this number in the list (the first, a number being listed once)
    pub fn level_index(&self, key: f32) -> Option<usize> {
        self.levels.iter().position(|l| same(l.key, key))
    }

    /// The level (by place in the list) a height is on: the highest one at or just under it, else
    /// the lowest
    pub fn level_by_height(&self, y: f32) -> Option<usize> {
        floor_of(self.levels.iter().map(|l| l.height), y)
    }

    /// A zone of two corners, on the level the number gives; none when no listed level has it
    pub fn zone(&self, key: f32, a: V3, b: V3) -> Option<Zone> {
        Some(Zone { level: Some(self.level_index(key)?), min: [a[0].min(b[0]), a[2].min(b[2])], max: [a[0].max(b[0]), a[2].max(b[2])] })
    }
}

/// A room action placed at a waypoint: breaching a door, or throwing a flashbang or frag into a room
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomAction {
    Breach,
    Flash,
    Frag,
    /// Work on a mission object
    Object,
}

/// A mission object as the 3D view shows it: its model's file (none: nothing to draw), place and turn
#[derive(Clone, Debug, PartialEq)]
pub struct PlanObject {
    pub model: Option<String>,
    pub at: V3,
    pub turn: [f32; 4],
}

/// What the map shows of one team: where it starts and the plan's points in order, and which of
/// them are waypoints
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Route {
    pub start: Option<[f32; 3]>,
    pub points: Vec<([f32; 3], bool)>,
    /// For each point, whether it has a go code and whether it has an action: they pick its marker
    pub marks: Vec<(bool, bool)>,
    /// For each point, its post when its action is SNIPE (0), COVER (1) or DEFEND (2), with its
    /// aim point (SNIPE and COVER only look at it)
    pub posts: Vec<Option<(usize, V3)>>,
    /// For each point, its room action (breach, flashbang, frag) when it has one
    pub room_actions: Vec<Option<RoomAction>>,
}

/// A model of the map's markers: its triangles, each in its material's colour (the marker
/// files carry no texture)
pub type MarkModel = Vec<([[f32; 3]; 3], Rgb)>;

/// The map's marker models: each team's waypoint marker (plain, with a go code, with an action,
/// with both) and the route link
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    pub waypoint: [[MarkModel; 4]; 4],
    pub link: MarkModel,
    /// The stair and ladder icons, as `ICON_MODELS` lists them
    pub icons: [IconModel; 4],
    /// The SNIPE, COVER and DEFEND arcs, as `ARC_MODELS` lists them
    pub arcs: [MarkModel; 3],
    /// The marker on a SNIPE or COVER waypoint's aim point
    pub focus: MarkModel,
    /// The BREACH, FLASHBANG ROOM and FRAG ROOM action icons
    pub breach_icon: MarkModel,
    pub flash_icon: MarkModel,
    pub frag_icon: MarkModel,
    /// Recon map marker models: terrorist (bit0=known, bit1=primary), hostage (same), landmark (primary), vehicle (primary)
    pub recon_ter: [MarkModel; 4],
    pub recon_hos: [MarkModel; 4],
    pub recon_lm: [MarkModel; 2],
    pub vehicle: [MarkModel; 2],
}

/// Recon marker and vehicle model files
pub const RECON_TER_MODELS: [&str; 4] = ["pm_ter.qob", "pm_lter.qob", "pm_pter.qob", "pm_plter.qob"];
pub const RECON_HOS_MODELS: [&str; 4] = ["pm_hos.qob", "pm_lhos.qob", "pm_phos.qob", "pm_plhos.qob"];
pub const RECON_LM_MODELS: [&str; 2] = ["pm_lm.qob", "pm_plm.qob"];
pub const VEHICLE_MODELS: [&str; 2] = ["sec_veh.qob", "prim_veh.qob"];
/// Vehicle path connector colours (matching r6_color_table.txt)
pub const VEHICLE_LINK_COLOURS: [&str; 2] = ["RSC_PMAP_SECONDAY_VEHICLE_CONNECTOR_ICON", "RSC_PMAP_PRIMARY_VEHICLE_CONNECTOR_ICON"];

/// One recon entry on the planning map (hostage team, terrorist team, landmark, or vehicle path)
#[derive(Clone, Debug, PartialEq)]
pub struct ReconMarker {
    pub name: String,
    pub title: String,
    pub desc: String,
    pub points: Vec<V3>,
    pub primary: bool,
    pub location_known: bool,
    pub vehicle: bool,
}

/// Icon frame in `pln_reconicons` for a recon group (0 hostage, 1 terrorist, 2 landmark/vehicle)
pub fn recon_icon_frame(group: usize, primary: bool, known: bool) -> u32 {
    match group {
        0 => match (primary, known) {
            (true, true) => 0x15,
            (true, false) => 0x16,
            (false, true) => 0x17,
            (false, false) => 0x18,
        },
        1 => match (primary, known) {
            (true, true) => 0x12,
            (true, false) => 0x14,
            (false, true) => 0x13,
            (false, false) => 0x11,
        },
        2 => if primary { 0x19 } else { 0x1a },
        _ => 0,
    }
}

/// Build the three recon marker groups (0 hostages, 1 terrorists, 2 landmarks + vehicles) from
/// mission teams, layout landmarks/vehicles, and `.mtd` texts. Primary entries are placed at the
/// front of their group list, others at the end.
pub fn build_recon_groups(teams: &[crate::mission::Team], layout: &crate::mission::Layout, mtd: &crate::mission::MissionText) -> [Vec<ReconMarker>; 3] {
    recon_groups_at(teams, layout, mtd, |t| t.starts.first().map(|s| s.0))
}

/// `build_recon_groups` as the game's planning map has them: each team's sign at one of the places its file gives it,
/// each as likely as another, drawn by `seed`; a place in no room (`in_room`) has neither sign nor entry
pub fn build_recon_groups_drawn(teams: &[crate::mission::Team], layout: &crate::mission::Layout, mtd: &crate::mission::MissionText, seed: u64, in_room: impl Fn(V3) -> bool) -> [Vec<ReconMarker>; 3] {
    // Spread the seed's bits first: seeds near each other must not draw alike
    let mut state = seed.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    recon_groups_at(teams, layout, mtd, |t| {
        crate::util::next_rng(&mut state);
        let n = t.starts.len().max(1) as u64;
        t.starts.get(((crate::util::next_rng(&mut state) >> 32) % n) as usize).map(|s| s.0).filter(|&p| in_room(p))
    })
}

/// The recon groups with each team's sign where `place` puts it
fn recon_groups_at(teams: &[crate::mission::Team], layout: &crate::mission::Layout, mtd: &crate::mission::MissionText, mut place: impl FnMut(&crate::mission::Team) -> Option<V3>) -> [Vec<ReconMarker>; 3] {
    let mut groups: [Vec<ReconMarker>; 3] = Default::default();
    let push = |list: &mut Vec<ReconMarker>, entry: ReconMarker| {
        if entry.primary {
            list.insert(0, entry);
        } else {
            list.push(entry);
        }
    };
    for t in teams {
        if !t.icon_shown {
            continue;
        }
        let Some(pos) = place(t) else { continue };
        let group = usize::from(t.first_member_terrorist);
        let primary = t.members.iter().any(|m| m.primary);
        let (title, desc) = mtd.team(&t.name).map_or_else(|| (t.name.clone(), String::new()), |(ti, d)| (ti.to_string(), d.to_string()));
        push(&mut groups[group], ReconMarker {
            name: t.name.clone(),
            title,
            desc,
            points: vec![pos],
            primary,
            location_known: t.location_known,
            vehicle: false,
        });
    }
    for lm in &layout.landmarks {
        let (title, desc) = mtd.landmark(&lm.name).map_or_else(|| (lm.name.clone(), String::new()), |(ti, d)| (ti.to_string(), d.to_string()));
        push(&mut groups[2], ReconMarker {
            name: lm.name.clone(),
            title,
            desc,
            points: vec![lm.at],
            primary: lm.primary,
            location_known: true,
            vehicle: false,
        });
    }
    for v in &layout.vehicles {
        if !v.icon_shown || v.path.is_empty() {
            continue;
        }
        let (title, desc) = mtd.vehicle(&v.name).map_or_else(|| (v.name.clone(), String::new()), |(ti, d)| (ti.to_string(), d.to_string()));
        push(&mut groups[2], ReconMarker {
            name: v.name.clone(),
            title,
            desc,
            points: v.path.clone(),
            primary: v.primary,
            location_known: true,
            vehicle: true,
        });
    }
    groups
}

/// The arcs' files: SNIPE, COVER, DEFEND
pub const ARC_MODELS: [&str; 3] = ["sniperArc.qob", "coverArc.qob", "defendArc.qob"];
/// The aim point's marker file
pub const FOCUS_MODEL: &str = "sniper_focus.qob";
/// The room actions' icon files: BREACH, FLASHBANG ROOM, FRAG ROOM
pub const BREACH_ICON_MODEL: &str = "dc_icon.qob";
pub const FLASH_ICON_MODEL: &str = "flashroom_icon.qob";
pub const FRAG_ICON_MODEL: &str = "grenaderoom_icon.qob";
/// How far below its level's floor a waypoint's arc lies
pub const ARC_DROP: f32 = 20.0;
/// How far above its level's floor the aim marker lies
pub const FOCUS_RAISE: f32 = 30.0;
/// How far above its level's floor a breach, flashbang or frag icon lies
pub const ROOM_ICON_RAISE: f32 = 12.0;

/// Place a room action's icon for a waypoint at `at` in `room`: breach in the middle of the
/// room's nearest doorway within 100, turned the way through it; flashbang or frag past the
/// nearest within 125, where `past` puts it (the doorway's place in the list, the room). Each lies
/// `ROOM_ICON_RAISE` above the floor. None when no doorway lies within reach.
pub fn room_action_mark(model: &MarkModel, action: RoomAction, room: u32, at: V3, floor: f32, doorways: &[Doorway], past: impl Fn(usize, u32) -> V3) -> Option<MarkModel> {
    use super::plan_orders::{BREACH_REACH_SQ, GRENADE_REACH_SQ};
    let breach = action == RoomAction::Breach;
    let i = plan_doorway::nearest(doorways, room, at, if breach { BREACH_REACH_SQ } else { GRENADE_REACH_SQ }, breach)?;
    let (to, turn) = if breach {
        let way = doorways[i].way_from(room);
        (doorways[i].centre, [way[0], way[2]])
    } else {
        (past(i, room), [0.0, 0.0])
    };
    Some(placed(model, [to[0], floor + ROOM_ICON_RAISE, to[2]], turn, [1.0; 3]))
}

/// Minimum flat distance between a waypoint and its aim point to turn a SNIPE or COVER arc
pub const ARC_AIM_MIN: f32 = 0.0001;

/// Flat direction from waypoint `at` to `aim` for a loaded SNIPE or COVER arc, or `None` when
/// they coincide within `ARC_AIM_MIN` so the arc keeps its node turn
pub fn arc_aim_turn(at: V3, aim: V3) -> Option<[f32; 2]> {
    let d = [aim[0] - at[0], aim[2] - at[2]];
    (d[0].hypot(d[1]) > ARC_AIM_MIN).then_some(d)
}

/// A waypoint's arc: at the waypoint across the map, `ARC_DROP` below the floor, unscaled, turned
/// toward `turn` (the flat way to the aim a right click gave it) or, never aimed, in its own turn
pub fn arc_mark(model: &MarkModel, at: V3, floor: f32, turn: Option<[f32; 2]>) -> MarkModel {
    placed(model, [at[0], floor - ARC_DROP, at[2]], turn.unwrap_or([0.0, 0.0]), [1.0; 3])
}

/// The key a waypoint's arc turn is kept under: its team and its place
pub fn arc_key(team: usize, at: V3) -> (usize, [u32; 3]) {
    (team, at.map(|v| (v + 0.0).to_bits()))
}

/// A textured model: its texture's name and its triangles, each corner with its u, v
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IconModel {
    pub texture: String,
    pub tris: Vec<([V3; 3], [[f32; 2]; 3])>,
}

/// A model's triangles with their texture places, and the texture of its first material (the
/// file's name without its extension)
pub fn icon_model(model: &crate::map::Model) -> IconModel {
    let texture = model.materials.materials.first().map(|m| m.filename.rsplit_once('.').map_or(m.filename.as_str(), |(n, _)| n).to_string()).unwrap_or_default();
    let mut tris = Vec::new();
    for o in &model.geometries.objects {
        for od in &o.object_datas {
            let uv = &od.texture_vertices.uv_coords;
            for (f, t) in od.faces.face_indices.iter().zip(od.faces.texture_indices.iter()) {
                let v = [f.0, f.1, f.2].map(|i| o.vertices.get(i as usize).map(|v| [v.x, v.y, v.z]));
                // Keep raw texture coordinates; the texture repeats in GL so exact 1.0 / -1.0 edges stay intact
                let c = [t.0, t.1, t.2].map(|i| uv.get(i as usize).map(|c| [c.u, c.v]));
                if let ([Some(a), Some(b), Some(d)], [Some(ua), Some(ub), Some(ud)]) = (v, c) {
                    tris.push(([a, b, d], [ua, ub, ud]));
                }
            }
        }
    }
    IconModel { texture, tris }
}

/// The stair and ladder icons' files: up and down stairs, up and down ladders
pub const ICON_MODELS: [&str; 4] = ["stairUpIcon.sob", "stairDownIcon.sob", "ladderUpIcon.sob", "ladderDownIcon.sob"];
/// Which icon a floor's icon name shows: stairupicon, stairdownicon, ladderupicon, and any other
/// name the ladder down icon
pub fn icon_kind(name: &str) -> usize {
    match name.to_ascii_lowercase().as_str() {
        "stairupicon" => 0,
        "stairdownicon" => 1,
        "ladderupicon" => 2,
        _ => 3,
    }
}

/// An icon's model scaled, turned by the icon's quaternion and moved to its place
pub fn icon_mark(model: &IconModel, icon: &crate::sht::Icon) -> Vec<([V3; 3], [[f32; 2]; 3])> {
    model.tris.iter().map(|(tri, uv)| (tri.map(|v| {
        let r = crate::motion::quat_rotate(icon.turn, [v[0] * icon.scale[0], v[1] * icon.scale[1], v[2] * icon.scale[2]]);
        [icon.at[0] + r[0], icon.at[1] + r[1], icon.at[2] + r[2]]
    }), *uv)).collect()
}

/// The marker files: a team's four waypoint markers by its colour word (plain, with an action,
/// with a go code, with both), and the route connector
pub const TEAM_WORD: [&str; 4] = ["blue", "red", "green", "gold"];
pub const WAYPOINT_KIND: [&str; 4] = ["wp", "ac", "gc", "gc_ac"];
pub const LINK_MODEL: &str = "waypointConnect.qob";
/// The connectors' colours, by team
pub const PATH: [&str; 4] = ["RSC_PMAP_BLUE_PATH", "RSC_PMAP_RED_PATH", "RSC_PMAP_GREEN_PATH", "RSC_PMAP_GOLD_PATH"];
/// How far above its level's floor a connector lies
pub const LINK_RAISE: f32 = 6.0;

/// Which of a team's four markers a waypoint shows: with an action and a go code, the action's,
/// the code's, or the plain one
pub fn marker_kind(code: bool, action: bool) -> usize {
    match (action, code) {
        (true, true) => 3,
        (true, false) => 1,
        (false, true) => 2,
        (false, false) => 0,
    }
}

/// The six numbers after the map info's five (A B, C D, E F): the waypoint markers' scale and the
/// connectors' width at the nearest and the farthest zoom, then the map icons' scale
pub fn parse_sizes(text: &str) -> Option<[f32; 6]> {
    let mut lines = text.lines().skip_while(|l| !l.contains("Plan map info")).skip(1)
        .map(|l| l.split("//").next().unwrap_or("").trim().to_string()).filter(|l| !l.is_empty()).skip(5);
    let mut out = [0.0; 6];
    for pair in out.chunks_mut(2) {
        let line = lines.next()?;
        let mut n = line.split_whitespace().map(|v| v.parse::<f32>().ok());
        pair[0] = n.next()??;
        pair[1] = n.next()??;
    }
    Some(out)
}

/// The waypoint markers' scale and the connectors' width at a zoom distance: each straight
/// between its nearest and farthest number as the distance goes from the least to the most (not
/// held inside them). Unscaled when the mission has no such numbers
pub fn marker_sizes(sizes: Option<[f32; 6]>, distance: f32, min: f32, max: f32) -> (f32, f32) {
    let Some(s) = sizes else { return (1.0, 1.0) };
    let t = if max != min { (distance - min) / (max - min) } else { 0.0 };
    (s[0] + (s[1] - s[0]) * t, s[2] + (s[3] - s[2]) * t)
}

/// A model turned about the height axis so its +z runs along the flat direction `dir` (left as it
/// is when `dir` is zero), scaled (x, y, z) and moved to `at`
fn placed(model: &MarkModel, at: V3, dir: [f32; 2], scale: V3) -> MarkModel {
    let len = dir[0].hypot(dir[1]);
    let (dx, dz) = if len > 0.0 { (dir[0] / len, dir[1] / len) } else { (0.0, 1.0) };
    model.iter().map(|(tri, c)| (tri.map(|v| {
        let (x, y, z) = (v[0] * scale[0], v[1] * scale[1], v[2] * scale[2]);
        [at[0] + x * dz + z * dx, at[1] + y, at[2] - x * dx + z * dz]
    }), *c)).collect()
}

/// A connector from waypoint `a` toward the next one `b`, on a level whose floor is at `floor`:
/// at `a` across the map, `LINK_RAISE` above the floor, its length the flat distance to `b` and
/// its width scaled. None when they are less than 1 apart
pub fn link(model: &MarkModel, a: V3, b: V3, floor: f32, width: f32) -> Option<MarkModel> {
    let dir = [b[0] - a[0], b[2] - a[2]];
    let d = dir[0].hypot(dir[1]);
    (d >= 1.0).then(|| placed(model, [a[0], floor + LINK_RAISE, a[2]], dir, [width, 1.0, d]))
}

/// A waypoint's marker: at the point across the map and on its level's floor, at the zoom's
/// scale, facing the next waypoint (the last keeps the model's own turn)
pub fn waypoint_mark(model: &MarkModel, at: V3, floor: f32, next: Option<V3>, scale: f32) -> MarkModel {
    // Only from 1 away on the flat, as a connector is laid; else the model's own turn
    let dir = next.map(|n| [n[0] - at[0], n[2] - at[2]]).filter(|d| d[0].hypot(d[1]) >= 1.0).unwrap_or_default();
    placed(model, [at[0], floor, at[2]], dir, [scale; 3])
}

/// A marker model's triangles, each in its material's diffuse colour (white with no material)
pub fn mark_model(model: &crate::map::Model) -> MarkModel {
    let mut out = Vec::new();
    for o in &model.geometries.objects {
        for od in &o.object_datas {
            let colour = model.materials.materials.get(od.material as usize)
                .map_or([255, 255, 255], |m| [m.diffuse.r, m.diffuse.g, m.diffuse.b].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8));
            for f in &od.faces.face_indices {
                let v = [f.0, f.1, f.2].map(|i| o.vertices.get(i as usize).map(|v| [v.x, v.y, v.z]));
                if let [Some(a), Some(b), Some(c)] = v {
                    out.push(([a, b, c], colour));
                }
            }
        }
    }
    out
}

/// The pixels a set of triangles covers inside a rectangle, to be drawn as runs
struct Mask {
    w: usize,
    h: usize,
    on: Vec<bool>,
}

impl Mask {
    fn new(rect: [f32; 4]) -> Mask {
        let (w, h) = (rect[2].max(0.0) as usize, rect[3].max(0.0) as usize);
        Mask { w, h, on: vec![false; w * h] }
    }

    /// A triangle of pixel points (relative to the rectangle): the pixels whose centres it holds
    fn tri(&mut self, p: [[f32; 2]; 3]) {
        let top = p.iter().map(|q| q[1]).fold(f32::MAX, f32::min);
        let bottom = p.iter().map(|q| q[1]).fold(f32::MIN, f32::max);
        if !(top.is_finite() && bottom.is_finite()) {
            return;
        }
        let first = (top - 0.5).ceil().max(0.0) as i64;
        let last = ((bottom - 0.5).floor() as i64).min(self.h as i64 - 1);
        for y in first..=last {
            let cy = y as f32 + 0.5;
            let mut xs = Vec::with_capacity(3);
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let (a, b) = (p[a], p[b]);
                if (a[1] <= cy && b[1] > cy) || (b[1] <= cy && a[1] > cy) {
                    xs.push(a[0] + (b[0] - a[0]) * (cy - a[1]) / (b[1] - a[1]));
                }
            }
            if xs.len() < 2 {
                continue;
            }
            let (lo, hi) = (xs.iter().copied().fold(f32::MAX, f32::min), xs.iter().copied().fold(f32::MIN, f32::max));
            let x0 = (lo - 0.5).ceil().max(0.0) as i64;
            let x1 = ((hi - 0.5).floor() as i64).min(self.w as i64 - 1);
            for x in x0..=x1 {
                self.on[y as usize * self.w + x as usize] = true;
            }
        }
    }

    /// The covered pixels as filled rows, each run of a row one fill
    fn runs(&self, rect: [f32; 4], colour: Rgb, out: &mut Vec<Draw>) {
        for y in 0..self.h {
            let mut x = 0;
            while x < self.w {
                if !self.on[y * self.w + x] {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < self.w && self.on[y * self.w + x] {
                    x += 1;
                }
                out.push(Draw::Fill { rect: [rect[0] + start as f32, rect[1] + y as f32, (x - start) as f32, 1.0], colour });
            }
        }
    }
}

/// A colour at half strength
fn half(c: Rgb) -> Rgb {
    c.map(|v| v / 2)
}

/// Of a room's planning levels, the one a record takes: the only one, else the first that is not `before`, the first
/// level of the room of the record it follows
fn pick_level(levels: &[f32], before: Option<f32>) -> Option<f32> {
    levels.iter().copied().find(|&k| before.is_some_and(|b| !same(k, b))).or_else(|| levels.first().copied())
}

/// The PLAN page's map
#[derive(Clone, Debug)]
pub struct PlanMap {
    pub camera: Camera,
    pub scene: Scene,
    /// The level shown, by place in `scene.levels`; it switches at once, the camera's height glides
    pub shown: usize,
    /// The team's waypoints shown (the four display buttons)
    pub display: [bool; 4],
    /// The selected record of the team the page shows, by place in the team's record list (route
    /// records included); the other teams' slots hold nothing that counts
    pub selected: [Option<usize>; 4],
    /// Where each team was left when another was picked (the original's remembered selections):
    /// cleared every time the page is shown
    pub remembered: [Option<usize>; 4],
    pub held: Held,
    /// The level, to say which level a point is on
    pub level: Option<std::sync::Arc<dyn crate::level::Level>>,
    /// The level's openings between rooms: the ORDERS tab's door actions are for these
    pub doorways: Vec<Doorway>,
    /// The level's rooms and floors, to say which room a waypoint is in
    pub sht: Option<std::sync::Arc<crate::sht::Sht>>,
    /// Where a grenade icon lies past each doorway, seen from its first and from its second room:
    /// worked out when the first such icon is drawn
    pub past: std::cell::OnceCell<Vec<[[f32; 3]; 2]>>,
    /// Waypoint playback (button 65): stepping forward every `PLAY_STEP` seconds
    pub playing: bool,
    pub play_timer: f32,
    /// The mission's objective objects: their type (1 Deactivate Security .. 7 Disarm Gun, 0 other),
    /// name and place, for the ORDERS tab's mission actions
    pub objects: Vec<(u8, String, [f32; 3])>,
    /// The same objects' models, for the 3D view
    pub object_models: Vec<PlanObject>,
    /// The marker models, and the mission's six marker sizes (none: unscaled)
    pub marks: Marks,
    pub sizes: Option<[f32; 6]>,
    /// The level's folder under map/, where its textures are looked for
    pub map_num: String,
    /// The `.map` file the level was read from, so its light file (`.dmp`) beside it can be read
    pub map_path: Option<std::path::PathBuf>,
    /// The arcs a right click turned toward their aim, by team and waypoint place: the flat way
    pub arc_turn: std::collections::HashMap<(usize, [u32; 3]), [f32; 2]>,
    /// The level of a waypoint added this session where its room is on more than one, by team and waypoint place
    pub level_pick: std::collections::HashMap<(usize, [u32; 3]), f32>,
    /// Recon map markers by group: 0 hostages, 1 terrorists, 2 landmarks & vehicles
    pub recon_groups: [Vec<ReconMarker>; 3],
    /// Which recon groups are currently shown on the planning map
    pub recon_shown: [bool; 3],
    /// Highlighted recon marker `(group, index)` on the planning map, if any
    pub recon_highlight: Option<(usize, usize)>,
    /// The blink's phase: the selected waypoint's marker and arc are drawn only while this is set
    pub blink_shown: bool,
    /// The wall-clock time after which the phase flips
    pub blink_due: std::time::Instant,
    /// The team whose selected waypoint blinks (the page's selected team)
    pub blink_team: usize,
}

impl PlanMap {
    /// The number of the room whose floor `at` stands on
    pub fn room_of(&self, at: V3) -> Option<u32> {
        let sht = self.sht.as_ref()?;
        sht.rooms[sht.area_of(at)?.0].name.parse().ok()
    }

    /// Where a grenade icon thrown from `room` through doorway `i` lies
    fn past_doorway(&self, i: usize, room: u32) -> V3 {
        let past = self.past.get_or_init(|| {
            let world = self.level.as_ref().map(|l| crate::collision::CollisionWorld::from_level(l.as_ref(), Default::default()));
            let wall = |from: V3, way: V3, reach: f32| {
                let hit = world.as_ref()?.level_raycast(from, way, reach)?;
                Some(([0, 1, 2].map(|k| from[k] + way[k] * hit.dist), hit.normal))
            };
            self.doorways.iter().map(|d| d.rooms.map(|r| d.past(r, wall))).collect()
        });
        past[i][usize::from(self.doorways[i].rooms[0] != room)]
    }

    /// A map of `scene`, the first level shown, the camera over the middle of its outlines
    pub fn new(info: &MapInfo, scene: Scene) -> PlanMap {
        let mut m = PlanMap { camera: Camera::new(info, [0.0; 3]), scene, shown: 0, display: [true; 4], selected: [None; 4], remembered: [None; 4], held: Held::default(), level: None, doorways: Vec::new(), sht: None, past: Default::default(), playing: false, play_timer: 0.0, objects: Vec::new(), object_models: Vec::new(), marks: Marks::default(), sizes: None, map_num: String::new(), map_path: None, arc_turn: Default::default(), level_pick: Default::default(), recon_groups: Default::default(), recon_shown: [true; 3], recon_highlight: None, blink_shown: true, blink_due: std::time::Instant::now() + std::time::Duration::from_millis(BLINK_MS), blink_team: 0 };
        let height = m.scene.levels.first().map_or(0.0, |l| l.height);
        let at = m.middle();
        m.camera.target = [at[0], height, at[1]];
        m.camera.pivot = height;
        m
    }

    /// The middle of the first level's outlines
    fn middle(&self) -> [f32; 2] {
        let (lo, hi) = self.walls_of(0).flatten().fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
        if lo[0] > hi[0] { [0.0, 0.0] } else { [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0] }
    }

    /// The outline segments of a level's own floors
    fn walls_of(&self, level: usize) -> impl Iterator<Item = [[f32; 2]; 2]> + '_ {
        let key = self.scene.levels.get(level).map_or(f32::NAN, |l| l.key);
        self.scene.levels.get(level).into_iter().flat_map(|l| l.rooms.iter()).flat_map(move |&r| {
            self.scene.rooms[r].floors.iter().filter(move |f| same(f.level, key)).flat_map(|f| f.walls.iter().copied())
        })
    }

    pub fn tick(&mut self, dt: f32) {
        self.camera.step(dt, self.held);
    }

    /// One level up or down the list, no wrap: it is shown at once, the target's height glides to
    /// its floor (x and z stay)
    pub fn change_floor(&mut self, up: bool) {
        let to = if up { (self.shown + 1).min(self.scene.levels.len().saturating_sub(1)) } else { self.shown.saturating_sub(1) };
        if to != self.shown {
            let t = self.camera.target;
            self.goto([t[0], t[2]], to);
        }
    }

    /// The frame of the floor button's picture: the first level, the last, or between (a map of
    /// one level shows the first)
    pub fn floor_frame(&self) -> u32 {
        if self.shown == 0 {
            0
        } else if self.shown + 1 == self.scene.levels.len() {
            2
        } else {
            1
        }
    }

    /// Pick a team's selected waypoint: its marker is drawn from now until the next flip
    pub fn select(&mut self, team: usize, to: Option<usize>) {
        self.select_keeping(team, to);
        self.remembered[team] = to;
    }

    /// The same without touching the team's remembered record (a load's own pick, a refresh)
    pub fn select_keeping(&mut self, team: usize, to: Option<usize>) {
        self.selected[team] = to;
        self.blink_team = team;
        self.blink_shown = true;
    }

    /// Restart the blink: drawn, and a full phase before its first flip
    pub fn blink_restart(&mut self, now: std::time::Instant) {
        self.blink_shown = true;
        self.blink_due = now + std::time::Duration::from_millis(BLINK_MS);
    }

    /// Once per frame, by the wall clock: past the due time the phase flips and the next flip is
    /// a phase on
    pub fn blink_tick(&mut self, now: std::time::Instant) {
        if now > self.blink_due {
            self.blink_due = now + std::time::Duration::from_millis(BLINK_MS);
            self.blink_shown = !self.blink_shown;
        }
    }

    /// Whether the record (by place in the team's list) is in its off phase
    fn blinked_off(&self, team: usize, n: usize) -> bool {
        !self.blink_shown && team == self.blink_team && self.selected[team] == Some(n)
    }

    pub fn note_added(&mut self, team: usize, at: V3, after: Option<V3>) {
        let before = after.and_then(|p| self.room_levels(p)?.first().copied());
        match self.room_levels(at).and_then(|levels| pick_level(levels, before)) {
            Some(key) => self.level_pick.insert(arc_key(team, at), key),
            None => self.level_pick.remove(&arc_key(team, at)),
        };
    }

    /// The planning levels of the room whose floor `p` stands on; none without the level's rooms or off them all
    fn room_levels(&self, p: V3) -> Option<&[f32]> {
        let sht = self.sht.as_ref()?;
        let (room, area) = sht.area_of(p)?;
        Some(&sht.rooms[room].areas[area].levels)
    }

    /// The level (by place in the list) a sign at `p` is on: its room's first; by height for a point in no room
    fn sign_level(&self, p: V3) -> Option<usize> {
        match self.room_levels(p).and_then(|l| l.first()) {
            Some(&key) => self.scene.level_index(key),
            None => self.level_by_height(p),
        }
    }

    /// The level (by place in the list) of each record of a team's plan: its room's one, or the first of its room's
    /// levels that is not the first of the room of the record before it; by height for a point in no room
    pub fn record_levels(&self, team: usize, points: &[(V3, bool)]) -> Vec<Option<usize>> {
        let mut before = None;
        points.iter().map(|&(p, _)| {
            let levels = self.room_levels(p);
            let key = self.level_pick.get(&arc_key(team, p)).copied().or_else(|| pick_level(levels?, before));
            before = levels.and_then(|l| l.first().copied());
            match key {
                Some(key) => self.scene.level_index(key),
                None => self.level_by_height(p),
            }
        }).collect()
    }

    /// The mission object nearest the selected waypoint's marker, when its action is work on one
    fn picture_object(&self, routes: &[Route; 4], team: usize) -> Option<PlanObject> {
        let n = self.selected[team].filter(|_| !(!self.blink_shown && team == self.blink_team))?;
        let r = &routes[team];
        if r.room_actions.get(n).copied().flatten() != Some(RoomAction::Object) {
            return None;
        }
        let level = self.record_levels(team, &r.points).get(n).copied().flatten()?;
        let (at, _) = *r.points.get(n)?;
        let marker = [at[0], self.scene.levels.get(level)?.height, at[2]];
        self.object_models.iter().min_by(|a, b| crate::util::dist3(a.at, marker).total_cmp(&crate::util::dist3(b.at, marker))).cloned()
    }

    /// Sets the highlighted RECON marker and shows it until the next blink flip
    pub fn set_recon_highlight(&mut self, to: Option<(usize, usize)>) {
        self.recon_highlight = to;
        if to.is_some() {
            self.blink_shown = true;
        }
    }

    /// Whether the highlighted RECON marker `(group, index)` is in its off phase
    fn recon_blinked_off(&self, group: usize, index: usize) -> bool {
        !self.blink_shown && self.recon_highlight == Some((group, index))
    }

    /// Show a level at once and glide the target to a point (x, z) at its floor's height
    pub fn goto(&mut self, at: [f32; 2], level: usize) {
        self.shown = level;
        let h = self.scene.levels.get(level).map_or(self.camera.target[1], |l| l.height);
        self.camera.pivot = h;
        self.camera.glide_to([at[0], h, at[1]]);
    }

    /// The connectors a team's route lays on the shown level: one from each point of its plan to the next, route
    /// points included, so the route bends where they are; each on every level of the room it runs to
    pub fn route_legs(&self, r: &Route) -> Vec<(V3, V3)> {
        r.points.windows(2).filter(|w| self.on_shown_floor(w[1].0)).map(|w| (w[0].0, w[1].0)).collect()
    }

    /// Whether the shown level is one of the point's room's; by height without the level's graph
    fn on_shown_floor(&self, p: V3) -> bool {
        let area = self.sht.as_ref().and_then(|s| s.area_of(p).map(|(r, a)| &s.rooms[r].areas[a]));
        match (area, self.scene.levels.get(self.shown)) {
            (Some(a), Some(l)) => a.levels.iter().any(|&k| same(k, l.key)),
            _ => self.level_by_height(p) == Some(self.shown),
        }
    }

    /// The point a press on the map's pixel stands for: the floor point under it, or the far end of
    /// the stairs or ladder there, the view then going to that end's floor. None when it hits no
    /// floor, or stairs that lead nowhere.
    pub fn pick_way(&mut self, frame: [f32; 4], px: [f32; 2]) -> Option<V3> {
        let at = self.pick_in(frame, px)?;
        let Some((sht, shown)) = self.sht.clone().zip(self.scene.levels.get(self.shown).map(|l| l.key)) else { return Some(at) };
        let Some(area) = sht.area_of(at) else { return Some(at) };
        match plan_stairs::stairs_pick(&sht, area, shown, at) {
            plan_stairs::Pick::Stays => Some(at),
            plan_stairs::Pick::Nothing => None,
            plan_stairs::Pick::Moved(to, key) => {
                if let Some(level) = self.scene.level_index(key) {
                    self.goto([to[0], to[2]], level);
                }
                Some(to)
            }
        }
    }

    /// Glide to the first insertion zone's centre, if the mission has one
    pub fn goto_zone(&mut self) {
        if let Some(z) = self.scene.first_insertion.clone() {
            if let Some(level) = z.level {
                self.goto(z.centre(), level);
            }
        }
    }

    /// The level (by place in the list) a point is on: the last of its room's levels the list
    /// has (where the view goes to a waypoint); without the level's rooms, as `level_by_height`
    pub fn level_of(&self, p: V3) -> Option<usize> {
        if let Some(map) = &self.level {
            if let Some(k) = crate::map_view::levels_at(map.as_ref(), p).last().and_then(|k| self.scene.level_index(*k)) {
                return Some(k);
            }
        }
        self.level_by_height(p)
    }

    /// The highest level whose floor is at or under the point (a little allowed for a step):
    /// the floor a plan's marker is drawn on
    pub fn level_by_height(&self, p: V3) -> Option<usize> {
        self.scene.level_by_height(p[1])
    }

    /// The floor point under a pixel of the flat map in `FRAME`
    pub fn pick(&self, px: [f32; 2]) -> Option<V3> {
        self.pick_in(FRAME, px)
    }

    /// The floor point under a pixel of the flat map in `frame`: the ray through it against the
    /// faces of the shown level's floors, the highest one hit winning. None when it hits no floor.
    /// The point is at the floor's true height.
    pub fn pick_in(&self, frame: [f32; 4], px: [f32; 2]) -> Option<V3> {
        let inner = [frame[0] + 1.0, frame[1] + 1.0, frame[2] - 2.0, frame[3] - 2.0];
        let (eye, dir) = self.camera.ray(inner, px);
        self.scene.floor_hit(self.shown, eye, dir, |p| self.camera.seen(p))
    }

    /// Whether a point's marker is in `FRAME`'s edge band (45 across, 30 up and down) or off view
    pub fn in_edge_band(&self, p: V3) -> bool {
        self.in_edge_band_in(FRAME, p)
    }

    /// Whether a point's marker is in `frame`'s edge band (45 across, 30 up and down) or off view
    pub fn in_edge_band_in(&self, frame: [f32; 4], p: V3) -> bool {
        let inner = [frame[0] + 1.0, frame[1] + 1.0, frame[2] - 2.0, frame[3] - 2.0];
        match self.camera.project(inner, p) {
            Some((px, _)) => px[0] < inner[0] + EDGE_BAND[0] || px[0] > inner[0] + inner[2] - EDGE_BAND[0] || px[1] < inner[1] + EDGE_BAND[1] || px[1] > inner[1] + inner[3] - EDGE_BAND[1],
            None => true,
        }
    }

    /// The draw list of the map in `FRAME`
    pub fn draws(&self, routes: &[Route; 4], team: usize, t: &Tables) -> Vec<Draw> {
        self.draws_in(FRAME, routes, team, t)
    }

    /// The draw list of the map in `frame`: black, the shown level (flat: the lower floors dimmed,
    /// its own floors, the zones, its outlines; 3D: its rooms squashed), each shown team's route
    /// on its own level, then the frame in the team's colour
    pub fn draws_in(&self, frame: [f32; 4], routes: &[Route; 4], team: usize, t: &Tables) -> Vec<Draw> {
        self.draws_pointing(frame, routes, team, t, false, false)
    }

    /// As `draws_in`; `point` marks the floor point at the middle of the view, which the pad's buttons act on
    /// while the map has the focus. The 3D view shows the selected record alone, or with `every_route` all that the
    /// flat map's level has (par+: plan_3d_routes)
    pub fn draws_pointing(&self, frame: [f32; 4], routes: &[Route; 4], team: usize, t: &Tables, point: bool, every_route: bool) -> Vec<Draw> {
        let inner = [frame[0] + 1.0, frame[1] + 1.0, frame[2] - 2.0, frame[3] - 2.0];
        let col = |k: &str| -> Rgb { t.colour(Some(k)) };
        let mut out = vec![Draw::Clip(Some(inner)), Draw::Fill { rect: inner, colour: [0, 0, 0] }];
        let cam = &self.camera;
        let line = |out: &mut Vec<Draw>, a: V3, b: V3, colour: Rgb| {
            if let Some((a, b)) = cam.line(inner, a, b) {
                out.push(Draw::Line { a: [a[0].round(), a[1].round()], b: [b[0].round(), b[1].round()], colour });
            }
        };
        let walls = |out: &mut Vec<Draw>, room: &RoomPlan, key: f32, colour: Rgb| {
            for f in room.floors.iter().filter(|f| same(f.level, key)) {
                for s in &f.walls {
                    line(out, [s[0][0], f.height, s[0][1]], [s[1][0], f.height, s[1][1]], colour);
                }
            }
        };
        // Its windows, then its unlocked doorways, then its locked ones, each in its colour
        // (scaled by `k`: a half for a lower floor)
        let openings = |out: &mut Vec<Draw>, room: &RoomPlan, key: f32, k: f32| {
            let scaled = |c: Rgb| c.map(|v| (v as f32 * k) as u8);
            let (window, unlocked, locked) = (scaled(col("RSC_PMAP_WINDOW_COLOR")), scaled(col("RSC_PMAP_UNLOCKED_DOOR_COLOR")), scaled(col("RSC_PMAP_LOCKED_DOOR_COLOR")));
            for f in room.floors.iter().filter(|f| same(f.level, key)) {
                let at = |p: [f32; 2]| [p[0], f.height, p[1]];
                for s in &f.windows {
                    line(out, at(s[0]), at(s[1]), window);
                }
                for want in [false, true] {
                    for (s, _) in f.doors.iter().filter(|(_, l)| *l == want) {
                        line(out, at(s[0]), at(s[1]), if want { locked } else { unlocked });
                    }
                }
            }
        };
        // The faces' fill: the pixels all of the faces cover, in one colour
        let fill = |out: &mut Vec<Draw>, rooms: &[&RoomPlan], key: f32, colour: Rgb| {
            let mut mask = Mask::new(inner);
            for f in rooms.iter().flat_map(|r| r.floors.iter()).filter(|f| same(f.level, key)) {
                for tri in &f.tris {
                    let p = tri.map(|c| cam.project(inner, c).map(|(p, _)| [p[0] - inner[0], p[1] - inner[1]]));
                    if let [Some(a), Some(b), Some(c)] = p {
                        mask.tri([a, b, c]);
                    }
                }
            }
            mask.runs(inner, colour, out);
        };
        let wall = col("RSC_PMAP_WALL_COLOR");
        if let Some(l) = self.scene.levels.get(self.shown) {
            let rooms: Vec<&RoomPlan> = l.rooms.iter().map(|&r| &self.scene.rooms[r]).collect();
            if cam.three_d {
                // The rooms of the level, each its own textured model, heights squashed about the
                // shown floor, without those the level's file keeps out
                let solid = l.rooms.iter().filter(|&&r| !self.scene.not_in_3d.contains(&(r, l.key))).map(|&r| self.scene.rooms[r].name.clone()).collect();
                out.push(Draw::Level3d { rect: inner, matrix: cam.clip_matrix(inner), rooms: solid, objects: self.picture_object(routes, team).into_iter().collect() });
            } else {
                // The levels before it in the list with a lower number, under the rooms it lists
                for m in self.scene.levels[..self.shown].iter().filter(|m| m.key < l.key) {
                    fill(&mut out, &rooms, m.key, col("RSC_PMAP_DIMMED_NAV_FLOOR"));
                    for r in &rooms {
                        walls(&mut out, r, m.key, half(wall));
                        openings(&mut out, r, m.key, 0.5);
                    }
                }
                fill(&mut out, &rooms, l.key, col("RSC_PMAP_NAV_FLOOR"));
                let zones = self.scene.insertions.iter().map(|z| (z, "RSC_PMAP_INSERTION_AREA")).chain(self.scene.extraction.iter().map(|z| (z, "RSC_PMAP_EXTRACTION_AREA")));
                for (z, colour) in zones.filter(|(z, _)| z.level == Some(self.shown)) {
                    let c = [[z.min[0], z.min[1]], [z.max[0], z.min[1]], [z.max[0], z.max[1]], [z.min[0], z.max[1]]]
                        .map(|p| cam.project(inner, [p[0], l.height, p[1]]).map(|(p, _)| [p[0] - inner[0], p[1] - inner[1]]));
                    if let [Some(a), Some(b), Some(c2), Some(d)] = c {
                        let mut mask = Mask::new(inner);
                        mask.tri([a, b, c2]);
                        mask.tri([a, c2, d]);
                        mask.runs(inner, col(colour), &mut out);
                    }
                }
                for r in &rooms {
                    walls(&mut out, r, l.key, wall);
                    openings(&mut out, r, l.key, 1.0);
                }
            }
        }
        // A model's triangles, each colour's pixels filled as one
        let model = |out: &mut Vec<Draw>, tris: &MarkModel, paint: Option<Rgb>| {
            let mut by: Vec<(Rgb, Mask)> = Vec::new();
            for (tri, c) in tris {
                let c = paint.unwrap_or(*c);
                let p = tri.map(|v| cam.project(inner, v).map(|(p, _)| [p[0] - inner[0], p[1] - inner[1]]));
                if let [Some(a), Some(b), Some(d)] = p {
                    let i = by.iter().position(|(k, _)| *k == c).unwrap_or_else(|| {
                        by.push((c, Mask::new(inner)));
                        by.len() - 1
                    });
                    by[i].1.tri([a, b, d]);
                }
            }
            for (c, mask) in by {
                mask.runs(inner, c, out);
            }
        };
        // The shown level's stair and ladder icons, on the flat map
        if let (Some(l), false) = (self.scene.levels.get(self.shown), cam.three_d) {
            for r in l.rooms.iter().map(|&r| &self.scene.rooms[r]) {
                for f in r.floors.iter().filter(|f| same(f.level, l.key)) {
                    for icon in &f.icons {
                        let m = &self.marks.icons[icon_kind(&icon.name)];
                        let tris: Vec<[[f32; 4]; 3]> = icon_mark(m, icon).iter().filter_map(|(tri, uv)| {
                            let p = tri.map(|v| cam.project(inner, v).map(|(p, _)| p));
                            match p {
                                [Some(a), Some(b), Some(c)] => Some([[a[0], a[1], uv[0][0], uv[0][1]], [b[0], b[1], uv[1][0], uv[1][1]], [c[0], c[1], uv[2][0], uv[2][1]]]),
                                _ => None,
                            }
                        }).collect();
                        if !tris.is_empty() {
                            out.push(Draw::Tris { texture: m.texture.clone(), tris });
                        }
                    }
                }
            }
        }
        let (scale, width) = marker_sizes(self.sizes, cam.distance, cam.min, cam.max);
        let shown = self.scene.levels.get(self.shown).map(|l| l.height);
        let alone = cam.three_d && !every_route;
        for (k, r) in routes.iter().enumerate().filter(|(k, _)| if alone { *k == team } else { self.display[*k] }) {
            let Some(floor) = shown else { break };
            // The plan's points in order, the waypoints with their go code and action (the team's
            // start is no point of its plan: a team with none shows nothing)
            let all: Vec<(V3, Option<(bool, bool)>)> = r.points.iter().enumerate()
                .map(|(i, (p, w))| (*p, w.then(|| r.marks.get(i).copied().unwrap_or_default())))
                .collect();
            let waypoints: Vec<usize> = (0..all.len()).filter(|&i| all[i].1.is_some() && (!alone || self.selected[k] == Some(i))).collect();
            let levels = self.record_levels(k, &r.points);
            // The height a level's things are drawn at here: on the shown level, or wherever the record drawn alone is
            let height = |level: Option<usize>| level.filter(|&l| alone || l == self.shown).and_then(|l| Some(self.scene.levels.get(l)?.height));
            // A connector from each point of the plan to the next, route points included, so the route bends where
            // they are; it lies on the level of the point it runs to
            for (from, to) in self.route_legs(r).into_iter().filter(|_| !alone) {
                if let Some(c) = link(&self.marks.link, from, to, floor, width) {
                    model(&mut out, &c, Some(col(PATH[k])));
                }
            }
            // Each post's arc under its waypoint, and a SNIPE or COVER waypoint's aim marker on the
            // level of its aim point
            for &i in &waypoints {
                let Some(Some((kind, aim))) = r.posts.get(i).copied() else { continue };
                let at = all[i].0;
                if self.blinked_off(k, i) {
                    continue;
                }
                if let Some(floor) = height(levels[i]) {
                    let turn = if kind < 2 {
                        self.arc_turn.get(&arc_key(k, at)).copied().or_else(|| arc_aim_turn(at, aim))
                    } else {
                        None
                    };
                    model(&mut out, &arc_mark(&self.marks.arcs[kind.min(2)], at, floor, turn), None);
                }
                if let Some(floor) = height(self.sign_level(aim)).filter(|_| kind < 2) {
                    model(&mut out, &placed(&self.marks.focus, [aim[0], floor + FOCUS_RAISE, aim[2]], [0.0, 0.0], [1.0; 3]), None);
                }
            }
            // Breach, flashbang and frag room action icons at or past the nearest doorway
            for &i in &waypoints {
                let Some(Some(action)) = r.room_actions.get(i).copied() else { continue };
                let at = all[i].0;
                let Some(floor) = height(levels[i]).filter(|_| !self.blinked_off(k, i)) else { continue };
                let icon = match action {
                    RoomAction::Breach => &self.marks.breach_icon,
                    RoomAction::Flash => &self.marks.flash_icon,
                    RoomAction::Frag => &self.marks.frag_icon,
                    RoomAction::Object => continue,
                };
                let mark = self.room_of(at).and_then(|room| room_action_mark(icon, action, room, at, floor, &self.doorways, |i, room| self.past_doorway(i, room)));
                if let Some(m) = mark {
                    model(&mut out, &m, None);
                }
            }
            for &i in &waypoints {
                let (at, marks) = (all[i].0, all[i].1.unwrap_or_default());
                if let Some(floor) = height(levels[i]).filter(|_| !self.blinked_off(k, i)) {
                    // Turned to the record after it, a route point too
                    let next = all.get(i + 1).map(|p| p.0);
                    let m = &self.marks.waypoint[k][marker_kind(marks.0, marks.1)];
                    model(&mut out, &waypoint_mark(m, at, floor, next, scale), None);
                }
            }
        }
        // Recon markers (hostages, terrorists, landmarks) and vehicles on the shown level
        if let Some(floor) = shown.filter(|_| !alone) {
            for g in 0..3 {
                if !self.recon_shown[g] {
                    continue;
                }
                for (idx, entry) in self.recon_groups[g].iter().enumerate() {
                    if self.recon_blinked_off(g, idx) {
                        continue;
                    }
                    if entry.vehicle {
                        let m = &self.marks.vehicle[usize::from(entry.primary)];
                        let link_col = col(VEHICLE_LINK_COLOURS[usize::from(entry.primary)]);
                        for w in entry.points.windows(2) {
                            if self.sign_level(w[0]) == Some(self.shown) || self.sign_level(w[1]) == Some(self.shown) {
                                if let Some(bar) = link(&self.marks.link, w[0], w[1], floor, width) {
                                    model(&mut out, &bar, Some(link_col));
                                }
                            }
                        }
                        for &pt in &entry.points {
                            if self.sign_level(pt) == Some(self.shown) {
                                model(&mut out, &placed(m, [pt[0], floor, pt[2]], [0.0, 0.0], [scale; 3]), None);
                            }
                        }
                    } else if let Some(&pt) = entry.points.first() {
                        if self.sign_level(pt) == Some(self.shown) {
                            let m = match g {
                                0 => &self.marks.recon_hos[usize::from(entry.primary) * 2 + usize::from(entry.location_known)],
                                1 => &self.marks.recon_ter[usize::from(entry.primary) * 2 + usize::from(entry.location_known)],
                                _ => &self.marks.recon_lm[usize::from(entry.primary)],
                            };
                            model(&mut out, &placed(m, [pt[0], floor, pt[2]], [0.0, 0.0], [scale; 3]), None);
                        }
                    }
                }
            }
        }
        let mid = [frame[0] + frame[2] / 2.0, frame[1] + frame[3] / 2.0];
        if let Some(p) = self.pick_in(frame, mid).filter(|_| point && !cam.three_d) {
            model(&mut out, &placed(&self.marks.focus, [p[0], p[1] + FOCUS_RAISE, p[2]], [0.0, 0.0], [1.0; 3]), None);
        }
        out.push(Draw::Clip(None));
        const FRAME_COLOUR: [&str; 4] = ["RSC_ACT_BLUE", "RSC_ACT_RED", "RSC_ACT_GREEN", "RSC_ACT_GOLD"];
        out.push(Draw::Outline { rect: frame, colour: col(FRAME_COLOUR[team % 4]) });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cam() -> Camera {
        Camera::new(&MapInfo { zoom: 2000.0, min: 500.0, max: 4000.0, rotation: 90.0, north: 0.0 }, [100.0, 0.0, 200.0])
    }

    #[test]
    fn the_info_is_read_from_the_mission_file() {
        let text = "// Gore info\n0\n\n// Plan map info.\n2000\t// Initial zoom distance( cm )\n500\t// Minimum\n4000\t// Maximum\n90\t// rotation\n0\t// north\n\n1\t2.5\n";
        assert_eq!(parse_info(text), Some(MapInfo { zoom: 2000.0, min: 500.0, max: 4000.0, rotation: 90.0, north: 0.0 }));
        assert_eq!(parse_info("nothing here"), None);
    }

    #[test]
    fn the_camera_sits_at_the_target_plus_the_distance_along_yaw_and_pitch() {
        let c = cam();
        let (eye, at) = c.eye();
        assert_eq!(at, [100.0, 0.0, 200.0]);
        let d = [eye[0] - at[0], eye[1] - at[1], eye[2] - at[2]];
        assert!((dot(d, d).sqrt() - 2000.0).abs() < 0.01);
        // 15 degrees off straight down, turned 90 degrees
        assert!((d[1] - 2000.0 * PITCH_START.cos()).abs() < 0.01);
        assert!((d[0] - 2000.0 * PITCH_START.sin()).abs() < 0.01 && d[2].abs() < 0.01);
        // The target is a world point: the height scale does not move it or the camera
        let mut c = cam();
        c.target[1] = 300.0;
        c.height_scale = 0.5;
        assert_eq!(c.eye().1[1], 300.0);
        // The direction is (0, cos p, -sin p) turned about the height axis by the yaw: yaw 0
        // puts the camera on -z, yaw 180 degrees on +z (measured at yaw 90: the camera on +x)
        let mut c = Camera::new(&MapInfo { rotation: 0.0, ..MapInfo::default() }, [0.0; 3]);
        let (eye, _) = c.eye();
        assert!(eye[0].abs() < 0.01 && eye[2] < -400.0, "{eye:?}");
        c.yaw = std::f32::consts::PI;
        assert!(c.eye().0[2] > 400.0);
    }

    #[test]
    fn the_3d_paint_squashes_about_the_shown_floor_and_the_flat_paint_keeps_true_heights() {
        let mut c = cam();
        c.pivot = 100.0;
        c.height_scale = 0.5;
        let rect = [185.0, 43.0, 430.0, 277.0];
        let flat = c.project(rect, [100.0, 300.0, 200.0]).unwrap();
        let true_200 = c.project(rect, [100.0, 200.0, 200.0]).unwrap();
        c.set_3d(true);
        let squashed = c.project(rect, [100.0, 300.0, 200.0]).unwrap();
        // 300 squashed about 100 by one half is 200
        assert!((squashed.1 - true_200.1).abs() < 1e-3 && (squashed.1 - flat.1).abs() > 50.0);
    }

    #[test]
    fn the_target_is_in_the_middle_of_the_view() {
        let c = cam();
        let rect = [185.0, 43.0, 430.0, 277.0];
        let (p, depth) = c.project(rect, [100.0, 0.0, 200.0]).unwrap();
        assert!((p[0] - 400.0).abs() < 0.5 && (p[1] - 181.5).abs() < 0.5, "{p:?}");
        assert!((depth - 2000.0).abs() < 0.01);
        // Behind the camera: nothing
        assert!(c.project(rect, [100.0, 900000.0, 200.0]).is_none());
    }

    #[test]
    fn a_ramp_starts_low_and_grows_after_a_second_to_its_limit() {
        assert_eq!(ramp(0.5, ZOOM_START, ZOOM_GROW, ZOOM_MAX), 500.0);
        assert_eq!(ramp(1.0, ZOOM_START, ZOOM_GROW, ZOOM_MAX), 500.0);
        assert_eq!(ramp(2.0, ZOOM_START, ZOOM_GROW, ZOOM_MAX), 660.0);
        assert_eq!(ramp(60.0, ZOOM_START, ZOOM_GROW, ZOOM_MAX), 1000.0);
        assert_eq!(ramp(61.0, PAN_START, PAN_GROW, PAN_MAX), 1200.0);
        assert!((ramp(3.0, ROTATE_START, ROTATE_GROW, ROTATE_MAX) - (0.785 + 2.0 * ROTATE_GROW)).abs() < 1e-6);
        assert_eq!(ramp(99.0, ROTATE_START, ROTATE_GROW, ROTATE_MAX), 1.57);
    }

    #[test]
    fn zoom_runs_at_its_rate_and_stops_at_the_limits() {
        let mut c = cam();
        c.step(0.5, Held { zoom_in: true, ..Held::default() });
        assert!((c.distance - 1750.0).abs() < 0.01);
        // After a second held the rate grows
        let mut c = cam();
        for _ in 0..100 {
            c.step(0.02, Held { zoom_in: true, ..Held::default() });
        }
        assert!(c.distance < 2000.0 - 2.0 * 500.0 + 1.0 && c.distance > 500.0, "{}", c.distance);
        for _ in 0..1000 {
            c.step(0.05, Held { zoom_in: true, ..Held::default() });
        }
        assert_eq!(c.distance, 500.0);
        for _ in 0..1000 {
            c.step(0.05, Held { zoom_out: true, ..Held::default() });
        }
        assert_eq!(c.distance, 4000.0);
        // Both together do nothing
        let before = c.distance;
        c.step(1.0, Held { zoom_in: true, zoom_out: true, ..Held::default() });
        assert_eq!(c.distance, before);
    }

    #[test]
    fn a_released_button_starts_its_ramp_again() {
        let mut c = cam();
        c.max = 1.0e6;
        for _ in 0..100 {
            c.step(0.05, Held { zoom_out: true, ..Held::default() });
        }
        c.step(0.05, Held::default());
        let before = c.distance;
        c.step(0.1, Held { zoom_out: true, ..Held::default() });
        assert!((c.distance - before - 50.0).abs() < 0.01);
    }

    #[test]
    fn pan_runs_in_the_yaw_frame_scaled_by_the_distance() {
        let mut c = cam();
        let before = c.target;
        c.step(0.1, Held { forward: true, ..Held::default() });
        // 600 a second, times 2000 / 500, for a tenth of a second, from the camera toward the
        // target: yaw 90 degrees puts the camera on +x
        let moved = [c.target[0] - before[0], c.target[2] - before[2]];
        assert!((moved[0] + 600.0 * 4.0 * 0.1).abs() < 0.5 && moved[1].abs() < 0.5, "{moved:?}");
        // Sideways is at right angles
        let mut c = cam();
        c.step(0.1, Held { right: true, ..Held::default() });
        assert!((c.target[0] - 100.0).abs() < 0.5 && (c.target[2] - 200.0 - 240.0).abs() < 0.5, "{:?}", c.target);
        // The back and left are the opposite
        let mut c = cam();
        c.step(0.1, Held { back: true, left: true, ..Held::default() });
        assert!(c.target[0] > 100.0 && c.target[2] < 200.0);
    }

    #[test]
    fn rotation_wraps_and_tilt_is_clamped() {
        let mut c = cam();
        c.step(0.1, Held { turn_right: true, ..Held::default() });
        assert!((c.yaw - (90f32.to_radians() + 0.0785)).abs() < 1e-4);
        c.yaw = 0.01;
        c.step(0.1, Held { turn_left: true, ..Held::default() });
        assert!(c.yaw > 6.0 && c.yaw < std::f32::consts::TAU, "{}", c.yaw);
        let mut c = cam();
        c.step(1.0, Held { tilt_down: true, ..Held::default() });
        assert_eq!(c.pitch, PITCH_MAX);
        c.step(1.0, Held { tilt_up: true, ..Held::default() });
        assert_eq!(c.pitch, PITCH_MIN);
    }

    // The 3D view's rooms are drawn through the very camera the outlines and markers use: the
    // clip matrix puts a point on the pixel `project` gives it, at a depth between the planes
    #[test]
    fn the_3d_views_clip_matrix_puts_points_where_project_does() {
        let mut c = cam();
        c.set_3d(true);
        c.step(0.5, Held::default());
        c.pivot = 33000.0;
        let rect = [185.0, 43.0, 430.0, 277.0];
        let m = c.clip_matrix(rect);
        let (eye, at) = c.eye();
        for p in [at, [at[0] + 300.0, at[1] + 120.0, at[2] - 200.0], [at[0] - 900.0, at[1] - 50.0, at[2] + 400.0]] {
            let Some((px, depth)) = c.project(rect, p) else { continue };
            let v = [p[0], p[1], p[2], 1.0];
            let clip: [f32; 4] = std::array::from_fn(|r| (0..4).map(|k| m[k * 4 + r] * v[k]).sum());
            let (nx, ny, nz) = (clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]);
            let got = [rect[0] + (nx + 1.0) * 0.5 * rect[2], rect[1] + (1.0 - ny) * 0.5 * rect[3]];
            assert!((got[0] - px[0]).abs() < 0.05 && (got[1] - px[1]).abs() < 0.05, "{got:?} vs {px:?} (eye {eye:?})");
            assert!((clip[3] - depth).abs() < 0.05 && (-1.0..=1.0).contains(&nz), "w {} depth {depth} z {nz}", clip[3]);
        }
    }

    #[test]
    fn the_height_scale_runs_between_flat_and_3d_at_half_a_unit_a_second() {
        let mut c = cam();
        assert_eq!((c.height_scale, c.three_d), (FLAT_SCALE, false));
        c.set_3d(true);
        assert!(c.three_d);
        c.step(1.0, Held::default());
        assert!((c.height_scale - 0.51).abs() < 1e-5, "{}", c.height_scale);
        c.step(1.0, Held::default());
        assert_eq!(c.height_scale, 1.0);
        c.step(5.0, Held::default());
        assert_eq!(c.height_scale, 1.0);
        // Off: lowered first, and the flat map comes back only when it is down
        c.set_3d(false);
        assert!(c.three_d);
        c.step(1.0, Held::default());
        assert!(c.three_d && (c.height_scale - 0.5).abs() < 1e-5);
        c.step(1.0, Held::default());
        assert_eq!((c.height_scale, c.three_d), (FLAT_SCALE, false));
    }

    #[test]
    fn a_pan_does_not_cancel_the_glide() {
        let mut c = cam();
        c.glide_to([300.0, 50.0, 600.0]);
        let pan = Held { right: true, ..Held::default() };
        c.step(0.1, pan);
        assert!(c.glide.is_some(), "still gliding");
        c.step(0.15, pan);
        assert!(c.glide.is_none(), "arrived");
        let mut p = cam();
        p.step(0.25, pan);
        // The glide went its whole way and the pan moved the view as well
        let moved = [p.target[0] - 100.0, p.target[2] - 200.0];
        assert!(moved[0].abs() + moved[1].abs() > 1.0);
        assert!((c.target[0] - (300.0 + moved[0])).abs() < 0.01 && (c.target[2] - (600.0 + moved[1])).abs() < 0.01, "{:?}", c.target);
    }

    #[test]
    fn a_change_of_centre_glides_for_a_fifth_of_a_second() {
        let mut c = cam();
        c.glide_to([300.0, 50.0, 600.0]);
        c.step(0.1, Held::default());
        assert!((c.target[0] - 200.0).abs() < 0.01 && (c.target[2] - 400.0).abs() < 0.01);
        c.step(0.15, Held::default());
        assert_eq!(c.target, [300.0, 50.0, 600.0]);
    }


    /// A flat square room of `size` at `height` on level `key`: its four walls and two faces
    fn square(key: f32, height: f32, at: [f32; 2], size: f32) -> FloorPlan {
        let [x, z] = at;
        let c = [[x, z], [x + size, z], [x + size, z + size], [x, z + size]];
        let walls = (0..4).map(|i| [c[i], c[(i + 1) % 4]]).collect();
        let p = |i: usize| [c[i][0], height, c[i][1]];
        FloorPlan { level: key, height, walls, tris: vec![[p(0), p(1), p(2)], [p(0), p(2), p(3)]], ..FloorPlan::default() }
    }

    fn room(name: &str, floors: Vec<FloorPlan>) -> RoomPlan {
        RoomPlan { name: name.to_string(), floors }
    }

    fn names(n: &[&str]) -> Vec<String> {
        n.iter().map(|s| s.to_string()).collect()
    }

    /// Three levels in the list's order 1, 2, 3 at 0 / 300 / 600: room "a" is on 1 and 2, room "b"
    /// on 2 only, room "c" on 3; level 2 lists a and b (and a name no room has), level 3 lists c and a
    fn building() -> Scene {
        let rooms = vec![
            room("a", vec![square(1.0, 0.0, [0.0, 0.0], 100.0), square(2.0, 300.0, [0.0, 0.0], 100.0)]),
            room("b", vec![square(2.0, 300.0, [200.0, 0.0], 100.0)]),
            room("c", vec![square(3.0, 600.0, [0.0, 0.0], 100.0)]),
        ];
        Scene::new(rooms, &[(1.0, 0.0, names(&["a"])), (2.0, 300.0, names(&["a", "b", "missing"])), (3.0, 600.0, names(&["c", "a"]))])
    }

    fn colours() -> Tables {
        let mut t = Tables::default();
        for (k, c) in [("RSC_PMAP_WALL_COLOR", [110, 110, 110]), ("RSC_PMAP_NAV_FLOOR", [0, 38, 51]), ("RSC_PMAP_DIMMED_NAV_FLOOR", [0, 15, 20]), ("RSC_PMAP_INSERTION_AREA", [35, 102, 125]), ("RSC_PMAP_EXTRACTION_AREA", [217, 217, 217]), ("RSC_PMAP_BLUE_PATH", [1, 2, 3]), ("RSC_PMAP_BLUE_WAYPOINT", [4, 5, 6]), ("RSC_PMAP_RED_PATH", [7, 7, 7])] {
            t.colours.insert(k.to_string(), c);
        }
        t
    }

    /// How many lines and how many fills of a colour the map draws
    fn drawn(m: &PlanMap, colour: Rgb) -> (usize, usize) {
        let out = m.draws(&Default::default(), 0, &colours());
        let lines = out.iter().filter(|d| matches!(d, Draw::Line { colour: c, .. } if *c == colour)).count();
        let fills = out.iter().filter(|d| matches!(d, Draw::Fill { colour: c, .. } if *c == colour)).count();
        (lines, fills)
    }

    fn over(scene: Scene) -> PlanMap {
        let mut m = PlanMap::new(&MapInfo { zoom: 800.0, min: 200.0, max: 4000.0, rotation: 0.0, north: 0.0 }, scene);
        m.camera.target = [150.0, 0.0, 50.0];
        m
    }

    #[test]
    fn the_levels_are_the_lists_in_its_order_and_a_name_no_room_has_is_skipped() {
        let s = building();
        assert_eq!(s.levels.iter().map(|l| l.key).collect::<Vec<_>>(), vec![1.0, 2.0, 3.0]);
        assert_eq!(s.levels[1].rooms, vec![0, 1]);
        assert_eq!(s.levels[2].rooms, vec![2, 0]);
        // Listed 2, 1: the order stays the file's, so up from the first is the level numbered 1
        let s = Scene::new(vec![room("a", vec![])], &[(2.0, 300.0, vec![]), (1.0, 0.0, vec![])]);
        let mut m = PlanMap::new(&MapInfo::default(), s);
        m.change_floor(true);
        assert_eq!(m.scene.levels[m.shown].key, 1.0);
    }

    #[test]
    fn a_floor_change_shows_the_level_at_once_and_glides_only_the_height() {
        let mut m = PlanMap::new(&MapInfo::default(), building());
        assert_eq!(m.camera.target, [50.0, 0.0, 50.0]);
        m.camera.target = [123.0, 0.0, 45.0];
        m.change_floor(true);
        // At once: the shown level is the next; the target has not moved yet
        assert_eq!((m.shown, m.camera.target), (1, [123.0, 0.0, 45.0]));
        m.tick(0.1);
        assert!((m.camera.target[1] - 150.0).abs() < 0.01 && m.camera.target[0] == 123.0 && m.camera.target[2] == 45.0);
        m.tick(0.1);
        assert_eq!(m.camera.target, [123.0, 300.0, 45.0]);
        // The top stays the top, the bottom the bottom: no wrap
        m.change_floor(true);
        m.change_floor(true);
        assert_eq!(m.shown, 2);
        m.change_floor(false);
        m.change_floor(false);
        m.change_floor(false);
        assert_eq!(m.shown, 0);
        assert_eq!(m.camera.pivot, 0.0);
    }

    #[test]
    fn the_floor_picture_shows_the_first_the_middle_or_the_last_level() {
        let mut m = PlanMap::new(&MapInfo::default(), building());
        assert_eq!(m.floor_frame(), 0);
        m.change_floor(true);
        assert_eq!(m.floor_frame(), 1);
        m.change_floor(true);
        assert_eq!(m.floor_frame(), 2);
        let one = Scene::new(vec![], &[(1.0, 0.0, vec![])]);
        assert_eq!(PlanMap::new(&MapInfo::default(), one).floor_frame(), 0);
    }

    #[test]
    fn the_shown_level_draws_its_rooms_in_full_colour_and_the_lower_levels_of_those_rooms_dimmed() {
        let mut m = over(building());
        let (wall, half) = ([110, 110, 110], [55, 55, 55]);
        // Level 1: its room's own floor and walls; nothing dimmed
        assert!(drawn(&m, wall).0 > 0);
        assert!(drawn(&m, [0, 38, 51]).1 > 0 && drawn(&m, [0, 15, 20]).1 == 0 && drawn(&m, half).0 == 0);
        // Level 2: rooms a and b on their own floor, room a's level 1 under it, dimmed with half walls
        m.change_floor(true);
        assert!(drawn(&m, [0, 15, 20]).1 > 0 && drawn(&m, half).0 > 0 && drawn(&m, wall).0 > 0);
        // Level 3 lists c and a: a's levels 1 and 2 are both lower (two half-wall sets); room b is
        // not listed, so it draws nothing, not even its lower floors
        let two = drawn(&m, half).0;
        m.change_floor(true);
        assert_eq!((two, drawn(&m, half).0), (4, 8));
    }

    // A floor's windows and doorways are drawn after its walls, each in its own colour: a window
    // in RSC_PMAP_WINDOW_COLOR, a doorway in RSC_PMAP_UNLOCKED_DOOR_COLOR, or
    // RSC_PMAP_LOCKED_DOOR_COLOR when its door is locked; on a lower floor at half colour
    #[test]
    fn the_map_draws_a_floors_windows_and_doorways_in_their_colours() {
        let mut b = building();
        for r in &mut b.rooms {
            for f in &mut r.floors {
                f.windows = vec![[[10.0, 0.0], [40.0, 0.0]]];
                f.doors = vec![([[100.0, 20.0], [100.0, 60.0]], false), ([[0.0, 20.0], [0.0, 60.0]], true)];
            }
        }
        let mut m = over(b);
        let mut t = colours();
        for (k, c) in [("RSC_PMAP_WINDOW_COLOR", [248, 0, 248]), ("RSC_PMAP_UNLOCKED_DOOR_COLOR", [0, 235, 35]), ("RSC_PMAP_LOCKED_DOOR_COLOR", [248, 0, 0])] {
            t.colours.insert(k.to_string(), c);
        }
        let count = |m: &PlanMap, c: Rgb| m.draws(&Default::default(), 0, &t).iter().filter(|d| matches!(d, Draw::Line { colour, .. } if *colour == c)).count();
        assert_eq!([[248, 0, 248], [0, 235, 35], [248, 0, 0]].map(|c| count(&m, c)), [1, 1, 1]);
        // After the walls: the last lines are the window, the unlocked doorway, the locked one
        let out = m.draws(&Default::default(), 0, &t);
        let lines: Vec<Rgb> = out.iter().filter_map(|d| if let Draw::Line { colour, .. } = d { Some(*colour) } else { None }).collect();
        assert_eq!(lines[lines.len() - 3..], [[248, 0, 248], [0, 235, 35], [248, 0, 0]]);
        // Level 2: room a's level 1 under it, its openings at half colour
        m.change_floor(true);
        assert_eq!([[124, 0, 124], [0, 117, 17], [124, 0, 0]].map(|c| count(&m, c)), [1, 1, 1]);
    }

    // A SNIPE, COVER or DEFEND waypoint shows its arc under it (in its own turn until a right click
    // turns it to the aim) and a SNIPE or COVER one its aim marker, each on its own level
    #[test]
    fn a_post_shows_its_arc_and_its_aim_marker() {
        let mut m = over(building());
        m.camera.target = [50.0, 0.0, 50.0];
        let tri = |c: Rgb| vec![([[-5.0, 0.0, 0.0], [5.0, 0.0, 0.0], [0.0, 0.0, 20.0]], c)];
        m.marks.arcs = [tri([1, 0, 0]), tri([2, 0, 0]), tri([3, 0, 0])];
        m.marks.focus = tri([4, 0, 0]);
        let mut routes: [Route; 4] = Default::default();
        routes[0] = Route { start: None, points: vec![([50.0, 0.0, 50.0], true), ([20.0, 0.0, 20.0], true)], marks: vec![(false, true); 2], posts: vec![Some((0, [80.0, 0.0, 50.0])), Some((2, [20.0, 0.0, 20.0]))], ..Route::default() };
        let t = colours();
        let fills = |out: &[Draw], c: Rgb| out.iter().filter(|d| matches!(d, Draw::Fill { colour, .. } if *colour == c)).count();
        let out = m.draws(&routes, 0, &t);
        assert!(fills(&out, [1, 0, 0]) > 0 && fills(&out, [3, 0, 0]) > 0 && fills(&out, [4, 0, 0]) > 0, "{out:?}");
        assert_eq!(fills(&out, [2, 0, 0]), 0, "no COVER waypoint");
        // Placed 20 below the floor, unscaled; its own turn until aimed, then toward the aim
        let a = arc_mark(&tri([1, 0, 0]), [50.0, 7.0, 50.0], 300.0, None);
        assert_eq!(a[0].0, [[45.0, 280.0, 50.0], [55.0, 280.0, 50.0], [50.0, 280.0, 70.0]]);
        let a = arc_mark(&tri([1, 0, 0]), [50.0, 7.0, 50.0], 300.0, Some([30.0, 0.0]));
        assert!((a[0].0[2][0] - 70.0).abs() < 1e-3 && (a[0].0[2][2] - 50.0).abs() < 1e-3, "{a:?}");
        // Loaded SNIPE and COVER arcs turn from (0,0,1) to the flat way waypoint -> aim; flat distance <= 0.0001 keeps model turn; DEFEND stays unturned
        assert_eq!(arc_aim_turn([50.0, 0.0, 50.0], [80.0, 10.0, 50.0]), Some([30.0, 0.0]));
        assert_eq!(arc_aim_turn([50.0, 0.0, 50.0], [50.0, 100.0, 50.0001]), None);
        let mut r_loaded = [Route::default(), Route::default(), Route::default(), Route::default()];
        r_loaded[0] = Route {
            start: None,
            points: vec![([50.0, 5.0, 50.0], true), ([50.0, 5.0, 50.0], true)],
            marks: vec![(true, true), (true, true)],
            posts: vec![Some((1, [80.0, 5.0, 50.0])), Some((2, [80.0, 5.0, 50.0]))],
            room_actions: vec![None, None],
        };
        let mut m2 = over(building());
        m2.marks.arcs = [tri([1, 0, 0]), tri([2, 0, 0]), tri([3, 0, 0])];
        m2.marks.focus = tri([4, 0, 0]);
        // Even if arc_turn has an entry for DEFEND, kind == 2 stays unturned; COVER turns toward aim [80, 50] (+x)
        let cover_turned = arc_mark(&m2.marks.arcs[1], [50.0, 5.0, 50.0], 0.0, arc_aim_turn([50.0, 5.0, 50.0], [80.0, 5.0, 50.0]));
        assert!((cover_turned[0].0[2][0] - 70.0).abs() < 1e-3 && (cover_turned[0].0[2][2] - 50.0).abs() < 1e-3, "{cover_turned:?}");
        let defend_unturned = arc_mark(&m2.marks.arcs[2], [50.0, 5.0, 50.0], 0.0, None);
        assert_eq!(defend_unturned[0].0[2], [50.0, -20.0, 70.0]);
        let out2 = m2.draws(&r_loaded, 0, &t);
        assert!(fills(&out2, [2, 0, 0]) > 0 && fills(&out2, [3, 0, 0]) > 0, "{out2:?}");
        // Another level shows neither
        m.change_floor(true);
        let up = m.draws(&routes, 0, &t);
        assert_eq!(fills(&up, [1, 0, 0]) + fills(&up, [4, 0, 0]), 0);
    }

    // A floor's stair and ladder icons are the icon models placed as the level's file puts them
    // (scaled, turned, moved) and drawn on the flat map of their level only
    #[test]
    fn the_flat_map_draws_its_levels_stair_and_ladder_icons() {
        let tri = |t: &str| IconModel { texture: t.into(), tris: vec![([[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 0.0, 10.0]], [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]])] };
        let icon = crate::sht::Icon { name: "ladderupicon".into(), at: [50.0, 0.0, 50.0], turn: [0.0, 0.70710677, 0.0, 0.70710677], scale: [2.0; 3] };
        let placed = icon_mark(&tri("a"), &icon);
        // A quarter turn about the height axis: +x goes to -z
        let p = placed[0].0[1];
        assert!((p[0] - 50.0).abs() < 1e-3 && (p[2] - 30.0).abs() < 1e-3, "{p:?}");
        assert_eq!((icon_kind("stairupicon"), icon_kind("StairDownIcon"), icon_kind("LADDERUPICON"), icon_kind("x")), (0, 1, 2, 3));
        assert_eq!(arc_key(0, [-0.0, 0.0, 1.0]), arc_key(0, [0.0, -0.0, 1.0]));
        let mut b = building();
        b.rooms[0].floors[0].icons = vec![icon];
        let mut m = over(b);
        m.marks.icons = [tri("su"), tri("sd"), tri("ladderup"), tri("ld")];
        let icons = |m: &PlanMap| m.draws(&Default::default(), 0, &colours()).into_iter().filter_map(|d| if let Draw::Tris { texture, tris } = d { Some((texture, tris.len())) } else { None }).collect::<Vec<_>>();
        assert_eq!(icons(&m), [("ladderup".to_string(), 1)], "level 1 shows its ladder icon in its texture");
        m.change_floor(true);
        assert!(icons(&m).is_empty(), "not on level 2");
    }

    // The 3D view draws the shown level's rooms' own models (textured, by the renderer) through the
    // map's camera, in place of their outlines
    #[test]
    fn the_3d_view_draws_the_shown_levels_rooms_as_models() {
        let mut m = over(building());
        m.change_floor(true);
        m.camera.set_3d(true);
        m.camera.step(2.0, Held::default());
        let out = m.draws(&Default::default(), 0, &colours());
        let rooms: Vec<Vec<String>> = out.iter().filter_map(|d| match d { Draw::Level3d { rooms, .. } => Some(rooms.clone()), _ => None }).collect();
        assert_eq!(rooms, [names(&["a", "b"])], "the shown level lists a and b");
        assert!(!out.iter().any(|d| matches!(d, Draw::Line { .. })), "no outlines in the 3D view");
    }

    // A room the level's file keeps out of the shown level's 3D view is not in it; the flat map still has it
    #[test]
    fn a_room_kept_out_of_the_3d_view_is_drawn_on_the_flat_map_alone() {
        let mut scene = building();
        scene.not_in_3d = vec![(1, 2.0)];
        let mut m = over(scene);
        let flat = |m: &PlanMap| m.draws(&Default::default(), 0, &colours());
        let models = |m: &PlanMap| flat(m).iter().filter_map(|d| match d { Draw::Level3d { rooms, .. } => Some(rooms.clone()), _ => None }).flatten().collect::<Vec<_>>();
        m.change_floor(true);
        let mut same = over(building());
        same.change_floor(true);
        assert_eq!(flat(&m), flat(&same), "the flat map is as without");
        m.camera.set_3d(true);
        m.camera.step(2.0, Held::default());
        assert_eq!(models(&m), names(&["a"]));
        m.change_floor(false);
        m.camera.step(2.0, Held::default());
        let first = &m.scene.levels[0];
        assert_eq!(models(&m).len(), first.rooms.len(), "it is kept out of the listed level only");
    }

    #[test]
    fn a_room_not_on_the_shown_level_draws_nothing_and_empty_area_is_black() {
        let rooms = vec![room("a", vec![square(1.0, 0.0, [0.0, 0.0], 100.0)]), room("b", vec![square(2.0, 300.0, [0.0, 0.0], 100.0)])];
        let s = Scene::new(rooms, &[(1.0, 0.0, names(&["a"])), (2.0, 300.0, names(&["b"]))]);
        let mut m = over(s);
        // Level 2 lists only b: a is not one of its rooms, so nothing is dimmed
        m.change_floor(true);
        assert_eq!(drawn(&m, [0, 15, 20]), (0, 0));
        let out = m.draws(&Default::default(), 0, &colours());
        assert!(matches!(&out[1], Draw::Fill { colour: [0, 0, 0], .. }));
        // A map with no levels is black inside its frame
        let m = PlanMap::new(&MapInfo::default(), Scene::default());
        assert_eq!(m.draws(&Default::default(), 0, &colours()).len(), 4);
    }

    #[test]
    fn a_zone_is_a_flat_filled_box_on_its_own_level_only() {
        let mut s = building();
        let zone = s.zone(2.0, [20.0, 0.0, 10.0], [80.0, 5.0, 60.0]).unwrap();
        assert_eq!((zone.level, zone.min, zone.max), (Some(1), [20.0, 10.0], [80.0, 60.0]));
        assert_eq!(s.zone(9.0, [0.0; 3], [1.0; 3]), None);
        s.insertions.push(zone);
        s.extraction = s.zone(3.0, [0.0; 3], [50.0, 0.0, 50.0]);
        let mut m = over(s);
        let (ins, ext) = ([35, 102, 125], [217, 217, 217]);
        assert_eq!((drawn(&m, ins).1, drawn(&m, ext).1), (0, 0));
        m.change_floor(true);
        assert!(drawn(&m, ins).1 > 0 && drawn(&m, ext).1 == 0);
        m.change_floor(true);
        m.camera.target = [25.0, 600.0, 25.0];
        assert!(drawn(&m, ins).1 == 0 && drawn(&m, ext).1 > 0);
        // No outline: lines only in the walls' colours
        assert_eq!((drawn(&m, ins).0, drawn(&m, ext).0), (0, 0));
        // A glide to the first insertion zone shows its level and goes to its centre
        let scene = m.scene.clone();
        let mut m = over(scene);
        m.scene.first_insertion = m.scene.insertions.first().cloned();
        m.goto_zone();
        assert_eq!(m.shown, 1);
        m.tick(0.2);
        assert_eq!(m.camera.target, [50.0, 300.0, 35.0]);
    }

    #[test]
    fn the_3d_view_draws_the_shown_levels_rooms_only_as_outlines() {
        let mut m = over(building());
        m.change_floor(true);
        m.camera.set_3d(true);
        m.camera.height_scale = 1.0;
        let out = m.draws(&Default::default(), 0, &colours());
        // Rooms a (two floors) and b of level 2: twelve walls at most; room c, on level 3, is not
        // drawn, and no floor fills
        assert!(out.iter().filter(|d| matches!(d, Draw::Line { .. })).count() <= 12);
        assert!(!out.iter().any(|d| matches!(d, Draw::Fill { colour: [0, 38, 51], .. })));
    }

    /// A one-triangle marker pointing along +z, in one colour
    fn arrow(colour: Rgb) -> MarkModel {
        vec![([[0.0, 0.0, 10.0], [5.0, 0.0, 0.0], [-5.0, 0.0, 0.0]], colour)]
    }

    /// The connector's quad: x is its width, +z its length
    fn connector() -> MarkModel {
        vec![([[4.0, 0.0, 0.0], [4.0, 0.0, 1.0], [-4.0, 0.0, 1.0]], [8, 8, 136]), ([[4.0, 0.0, 0.0], [-4.0, 0.0, 1.0], [-4.0, 0.0, 0.0]], [8, 8, 136])]
    }

    #[test]
    fn the_marker_kind_follows_the_action_and_the_go_code() {
        assert_eq!(marker_kind(false, false), 0);
        assert_eq!(marker_kind(false, true), 1);
        assert_eq!(marker_kind(true, false), 2);
        assert_eq!(marker_kind(true, true), 3);
        assert_eq!(WAYPOINT_KIND, ["wp", "ac", "gc", "gc_ac"]);
    }

    #[test]
    fn the_marker_sizes_follow_the_zoom_between_the_mission_numbers() {
        let text = "// Plan map info.\n2000\t// zoom\n500\n4000\n90\n0\n\n1\t2.5\n2.5\t6\n1\t2.5\n\n0\t// weeks\n";
        let s = parse_sizes(text).unwrap();
        assert_eq!(s, [1.0, 2.5, 2.5, 6.0, 1.0, 2.5]);
        assert_eq!(marker_sizes(Some(s), 500.0, 500.0, 4000.0), (1.0, 2.5));
        assert_eq!(marker_sizes(Some(s), 4000.0, 500.0, 4000.0), (2.5, 6.0));
        assert_eq!(marker_sizes(Some(s), 2250.0, 500.0, 4000.0), (1.75, 4.25));
        assert_eq!(parse_sizes("// Plan map info.\n1\n2\n3\n4\n5\n"), None);
    }

    #[test]
    fn a_connector_lies_from_its_point_toward_the_next_six_above_the_floor() {
        let out = link(&connector(), [0.0, 50.0, 0.0], [0.0, 999.0, 10.0], 100.0, 2.0).unwrap();
        let vs: Vec<V3> = out.iter().flat_map(|(t, _)| t.iter().copied()).collect();
        assert!(vs.iter().all(|v| v[1] == 106.0));
        assert!(vs.iter().all(|v| (v[0].abs() - 8.0).abs() < 1e-4));
        assert!(vs.iter().all(|v| v[2] == 0.0 || (v[2] - 10.0).abs() < 1e-4));
        // Turned: from (0, 0) toward (10, 0), its length runs along +x
        let out = link(&connector(), [0.0, 0.0, 0.0], [10.0, 0.0, 0.0], 0.0, 1.0).unwrap();
        assert!(out.iter().flat_map(|(t, _)| t.iter()).any(|v| (v[0] - 10.0).abs() < 1e-4));
        // Under 1 apart: nothing laid
        assert!(link(&connector(), [0.0, 0.0, 0.0], [0.5, 0.0, 0.0], 0.0, 1.0).is_none());
    }

    #[test]
    fn a_marker_sits_on_its_floor_and_faces_its_next_point() {
        let m = waypoint_mark(&arrow([1, 1, 1]), [5.0, 77.0, 5.0], 0.0, Some([15.0, 0.0, 5.0]), 2.0);
        let tip = m[0].0[0];
        assert!((tip[0] - 25.0).abs() < 1e-4 && tip[1] == 0.0 && (tip[2] - 5.0).abs() < 1e-4, "{tip:?}");
        // The last point keeps the model's own turn
        let m = waypoint_mark(&arrow([1, 1, 1]), [5.0, 77.0, 5.0], 300.0, None, 1.0);
        assert_eq!(m[0].0[0], [5.0, 300.0, 15.0]);
    }

    #[test]
    fn the_map_draws_each_teams_markers_and_connectors_from_their_models() {
        let mut m = over(building());
        m.camera.target = [50.0, 0.0, 50.0];
        m.marks.waypoint[1] = [arrow([9, 0, 0]), arrow([9, 1, 0]), arrow([9, 2, 0]), arrow([9, 3, 0])];
        m.marks.link = connector();
        let mut routes: [Route; 4] = Default::default();
        routes[1] = Route { start: Some([0.0, 0.0, 0.0]), points: vec![([10.0, 0.0, 10.0], true), ([60.0, 0.0, 0.0], false), ([50.0, 0.0, 50.0], true)], marks: vec![(false, false), (false, false), (true, true)], ..Route::default() };
        let t = colours();
        let fills = |out: &[Draw], c: Rgb| out.iter().filter(|d| matches!(d, Draw::Fill { colour, .. } if *colour == c)).count();
        let out = m.draws(&routes, 0, &t);
        assert!(matches!(out.first(), Some(Draw::Clip(Some(_)))));
        assert!(matches!(out.last(), Some(Draw::Outline { rect, .. }) if *rect == FRAME));
        // The first point is a plain waypoint, the last has a code and an action; the route point
        // between them has no marker
        assert!(fills(&out, [9, 0, 0]) > 0 && fills(&out, [9, 3, 0]) > 0, "{out:?}");
        assert_eq!(fills(&out, [9, 1, 0]) + fills(&out, [9, 2, 0]), 0);
        // The team's start is no point of its plan: a team with only a start shows nothing
        let mut bare: [Route; 4] = Default::default();
        bare[1] = Route { start: Some([0.0, 0.0, 0.0]), ..Default::default() };
        let none = m.draws(&bare, 0, &t);
        assert_eq!(fills(&none, [9, 0, 0]) + fills(&none, t.colour(Some("RSC_PMAP_RED_PATH"))), 0);
        // A connector from each point to the next, the route point between the waypoints included, so the route
        // bends where its route points are; in the team's path colour; no lines
        let path = t.colour(Some("RSC_PMAP_RED_PATH"));
        assert!(fills(&out, path) > 0);
        assert_eq!(m.route_legs(&routes[1]), [([10.0, 0.0, 10.0], [60.0, 0.0, 0.0]), ([60.0, 0.0, 0.0], [50.0, 0.0, 50.0])], "two connectors: waypoint to route point, route point to waypoint");
        assert!(!out.iter().any(|d| matches!(d, Draw::Line { colour, .. } if *colour == path)));
        // A team whose display is off draws none of it, nor on another level
        m.display[1] = false;
        assert_eq!(fills(&m.draws(&routes, 0, &t), [9, 0, 0]), 0);
        m.display[1] = true;
        m.change_floor(true);
        m.change_floor(true);
        assert_eq!(fills(&m.draws(&routes, 0, &t), [9, 0, 0]), 0);
    }

    #[test]
    fn the_blink_flips_every_500_ms_of_real_time_and_hides_only_the_selected_marker_and_arc() {
        let t0 = std::time::Instant::now();
        let ms = |n: u64| t0 + std::time::Duration::from_millis(n);
        let mut m = over(building());
        m.camera.target = [50.0, 0.0, 50.0];
        m.marks.waypoint[1] = [arrow([9, 0, 0]), arrow([9, 1, 0]), arrow([9, 2, 0]), arrow([9, 3, 0])];
        m.marks.waypoint[2] = [arrow([8, 0, 0]), arrow([8, 1, 0]), arrow([8, 2, 0]), arrow([8, 3, 0])];
        m.marks.arcs = [arrow([7, 0, 0]), arrow([7, 1, 0]), arrow([7, 2, 0])];
        m.marks.focus = arrow([6, 0, 0]);
        m.marks.link = connector();
        let route = Route {
            start: Some([0.0, 0.0, 0.0]),
            points: vec![([10.0, 0.0, 10.0], true), ([50.0, 0.0, 50.0], true)],
            marks: vec![(false, false), (true, true)],
            posts: vec![None, Some((0, [20.0, 0.0, 20.0]))],
            ..Route::default()
        };
        let plain = Route { posts: Vec::new(), ..route.clone() };
        let routes: [Route; 4] = [Route::default(), route, plain, Route::default()];
        m.select(1, Some(1));
        m.selected[2] = Some(1);
        m.blink_due = ms(0);
        let t = colours();
        let fills = |m: &PlanMap, c: Rgb| m.draws(&routes, 0, &t).iter().filter(|d| matches!(d, Draw::Fill { colour, .. } if *colour == c)).count();
        let path = t.colour(Some("RSC_PMAP_RED_PATH"));
        let (marker, arc, focus, other, link_fill) = (fills(&m, [9, 3, 0]), fills(&m, [7, 0, 0]), fills(&m, [6, 0, 0]), fills(&m, [8, 3, 0]), fills(&m, path));
        assert!(marker > 0 && arc > 0 && focus > 0 && other > 0);
        // Not yet due: nothing flips
        m.blink_tick(ms(0));
        assert!(m.blink_shown);
        // Past due: off for 500 ms; the marker and its arc are gone, nothing else
        m.blink_tick(ms(10));
        assert!(!m.blink_shown);
        assert_eq!((fills(&m, [9, 3, 0]), fills(&m, [7, 0, 0])), (0, 0));
        assert!(fills(&m, [9, 0, 0]) > 0, "the other waypoint stays");
        assert_eq!((fills(&m, [6, 0, 0]), fills(&m, [8, 3, 0]), fills(&m, path)), (0, other, link_fill), "the aim marker goes too");
        // Inside the phase nothing flips; after it, on again
        m.blink_tick(ms(400));
        assert!(!m.blink_shown);
        m.blink_tick(ms(511));
        assert!(m.blink_shown);
        assert_eq!(fills(&m, [9, 3, 0]), marker);
        // Any selection change shows the marker; a restart shows it and waits a full phase
        m.blink_shown = false;
        m.select(1, Some(0));
        assert!(m.blink_shown);
        m.blink_shown = false;
        m.blink_restart(ms(600));
        assert!(m.blink_shown);
        m.blink_tick(ms(1000));
        assert!(m.blink_shown);
    }

    #[test]
    fn a_triangle_covers_the_pixels_whose_centres_it_holds() {
        let mut mask = Mask::new([0.0, 0.0, 8.0, 8.0]);
        mask.tri([[0.0, 0.0], [8.0, 0.0], [0.0, 8.0]]);
        let covered = mask.on.iter().filter(|b| **b).count();
        assert!((28..=36).contains(&covered), "{covered}");
        assert!(mask.on[0] && !mask.on[7 * 8 + 7]);
        let mut out = Vec::new();
        mask.runs([10.0, 20.0, 8.0, 8.0], [1, 2, 3], &mut out);
        assert!(matches!(out[0], Draw::Fill { rect: [10.0, 20.0, w, 1.0], .. } if w == 8.0));
    }

    fn middle_pixel() -> [f32; 2] {
        [FRAME[0] + FRAME[2] / 2.0, FRAME[1] + FRAME[3] / 2.0]
    }

    // A floor no box holds never hides one: it takes the click only where the ray meets no other
    #[test]
    fn a_floor_no_box_holds_does_not_hide_the_floor_under_it() {
        let mut over = square(1.0, 100.0, [0.0, 0.0], 200.0);
        over.beyond = over.tris.clone();
        let rooms = vec![RoomPlan { name: "r".into(), floors: vec![square(1.0, 0.0, [0.0, 0.0], 100.0), over] }];
        let scene = Scene::new(rooms, &[(1.0, 0.0, vec!["r".into()])]);
        let at = |x: f32| scene.floor_hit(0, [x, 1000.0, 50.0], [0.0, -1.0, 0.0], |p| p).map(|p| p[1]);
        assert_eq!((at(50.0), at(150.0)), (Some(0.0), Some(100.0)));
    }

    #[test]
    fn a_click_picks_the_floor_point_under_the_pixel_of_the_shown_level_only() {
        let mut m = over(building());
        // Level 1 shown: room "a" is at height 0
        m.camera.target = [50.0, 0.0, 50.0];
        let p = m.pick(middle_pixel()).expect("the middle of the view is on room a");
        assert!((p[0] - 50.0).abs() < 1.0 && (p[2] - 50.0).abs() < 1.0 && p[1].abs() < 0.01, "{p:?}");
        // Off every floor: no hit
        m.camera.target = [5000.0, 0.0, 5000.0];
        assert_eq!(m.pick(middle_pixel()), None);
        // Level 2 shown: its floor of room "a" is at 300, and level 1's floor under it is not picked
        m.shown = 1;
        m.camera.target = [50.0, 300.0, 50.0];
        let p = m.pick(middle_pixel()).unwrap();
        assert!((p[1] - 300.0).abs() < 0.01, "{p:?}");
    }

    /// The building's graph: room "a"'s area on the levels `levels`, over all of it, and a loft
    /// area on level 3 alone beside it, a ladder line joining them at x 150
    fn graph(levels: &[f32]) -> std::sync::Arc<crate::sht::Sht> {
        use crate::sht::{Area, FloorTri, Link, Room, Sht};
        // A floor triangle that holds every point of its room's box
        let tri = |y: f32| FloorTri { top: y, bottom: y, ..FloorTri::default() };
        let area = |levels: &[f32], k: u16| Area { levels: levels.to_vec(), floor_tris: vec![k], links: vec![0], ..Area::default() };
        let room = |areas, y: f32, x: f32| Room { areas, floor_tris: vec![tri(y)], bounds: [x, y - 10.0, -1000.0, x + 150.0, y + 200.0, 1000.0], ..Room::default() };
        std::sync::Arc::new(Sht {
            rooms: vec![room(vec![area(levels, 0)], 0.0, 0.0), room(vec![area(&[3.0], 0)], 600.0, 150.0)],
            links: vec![Link { name: "a_ladder".into(), ends: [(0, 0), (1, 0)], line: [[100.0, 0.0], [100.0, 100.0]], points: [[90.0, 0.0, 50.0], [180.0, 600.0, 50.0]], ..Link::default() }],
        })
    }

    #[test]
    fn a_connector_is_laid_on_every_level_of_the_room_it_runs_to() {
        let mut m = over(building());
        m.sht = Some(graph(&[1.0, 2.0]));
        let r = Route { points: vec![([10.0, 0.0, 10.0], true), ([60.0, 0.0, 10.0], true)], ..Route::default() };
        for (shown, legs) in [(0, 1), (1, 1), (2, 0)] {
            m.shown = shown;
            assert_eq!(m.route_legs(&r).len(), legs, "level {shown}");
        }
    }

    #[test]
    fn a_pick_beside_a_ladder_goes_to_the_far_end_and_shows_its_floor() {
        let mut m = over(building());
        m.sht = Some(graph(&[1.0]));
        m.camera.target = [90.0, 0.0, 50.0];
        assert_eq!(m.pick_way(FRAME, middle_pixel()), Some([180.0, 600.0, 50.0]));
        assert_eq!(m.shown, 2);
        // Away from the line the point stays
        m.shown = 0;
        m.camera = Camera::new(&MapInfo { zoom: 800.0, min: 200.0, max: 4000.0, rotation: 0.0, north: 0.0 }, [20.0, 0.0, 50.0]);
        let p = m.pick_way(FRAME, middle_pixel()).unwrap();
        assert!((p[0] - 20.0).abs() < 1.0, "{p:?}");
        assert_eq!(m.shown, 0);
    }

    #[test]
    fn the_point_the_pad_acts_on_is_marked_with_the_aim_mark() {
        let mut m = over(building());
        m.camera.target = [50.0, 0.0, 50.0];
        m.marks.focus = vec![([[-40.0, 0.0, -40.0], [40.0, 0.0, -40.0], [0.0, 0.0, 40.0]], [4, 0, 0])];
        let marked = |point: bool| m.draws_pointing(FRAME, &Default::default(), 0, &colours(), point, false).iter().any(|d| matches!(d, Draw::Fill { colour: [4, 0, 0], .. }));
        assert!(marked(true));
        assert!(!marked(false));
    }

    #[test]
    fn of_floors_over_one_another_on_the_shown_level_the_highest_hit_wins() {
        let rooms = vec![room("low", vec![square(1.0, 0.0, [0.0, 0.0], 200.0)]), room("high", vec![square(1.0, 40.0, [0.0, 0.0], 200.0)])];
        let mut m = over(Scene::new(rooms, &[(1.0, 0.0, names(&["low", "high"]))]));
        m.camera.target = [100.0, 0.0, 100.0];
        let p = m.pick(middle_pixel()).unwrap();
        assert!((p[1] - 40.0).abs() < 0.01, "{p:?}");
    }

    #[test]
    fn a_marker_near_the_frames_edge_is_in_the_band_and_one_in_the_middle_is_not() {
        let mut m = over(building());
        m.camera.target = [50.0, 0.0, 50.0];
        assert!(!m.in_edge_band([50.0, 0.0, 50.0]));
        // Far to one side: off the view
        assert!(m.in_edge_band([5050.0, 0.0, 50.0]));
    }

    #[test]
    fn clip_matrix_does_not_clip_target_on_large_max_zoom_maps() {
        let info = MapInfo { zoom: 40000.0, min: 500.0, max: 40000.0, rotation: 0.0, north: 0.0 };
        let c = Camera::new(&info, [0.0, 0.0, 0.0]);
        let m = c.clip_matrix([185.0, 43.0, 430.0, 277.0]);
        let z = m[14];
        let w = m[15];
        assert!(w > 0.0 && (z / w).abs() < 1.0, "ndc z = {}", z / w);
    }

    // An insertion zone is its flat box and nothing more: no sign lies on it
    #[test]
    fn an_insertion_zone_has_no_sign_on_it() {
        let mut s = building();
        s.insertions = vec![s.zone(1.0, [20.0, 0.0, 20.0], [80.0, 0.0, 80.0]).unwrap()];
        let mut m = over(s);
        m.camera.target = [50.0, 0.0, 50.0];
        let signs = m.draws(&Default::default(), 0, &colours()).iter().filter(|d| matches!(d, Draw::Tris { .. })).count();
        assert_eq!(signs, 0);
    }

    #[test]
    fn recon_markers_and_vehicles_order_primary_first_pick_models_and_draw_on_their_floor() {
        use crate::mission::{Alertness, Landmark, Layout, Member, MissionText, Plan as MPlan, Stance, Team as MTeam, Vehicle};
        // Icon frames for all 10 combinations
        assert_eq!(recon_icon_frame(0, true, true), 0x15);
        assert_eq!(recon_icon_frame(0, true, false), 0x16);
        assert_eq!(recon_icon_frame(0, false, true), 0x17);
        assert_eq!(recon_icon_frame(0, false, false), 0x18);
        assert_eq!(recon_icon_frame(1, true, true), 0x12);
        assert_eq!(recon_icon_frame(1, true, false), 0x14);
        assert_eq!(recon_icon_frame(1, false, true), 0x13);
        assert_eq!(recon_icon_frame(1, false, false), 0x11);
        assert_eq!(recon_icon_frame(2, true, true), 0x19);
        assert_eq!(recon_icon_frame(2, false, true), 0x1a);

        let mk_team = |name: &str, ter: bool, shown: bool, known: bool, primary: bool, starts: Vec<(V3, f32)>| MTeam {
            name: name.into(),
            terrorists: ter,
            location_known: known,
            icon_shown: shown,
                active: true,
            first_member_terrorist: ter,
            members: vec![Member { name: name.into(), actor: String::new(), kit: String::new(), alertness: Alertness::Bored, stance: Stance::Stand, radio: false, phone: false, primary }],
            starts,
            plan: MPlan::default(),
            reactions: Vec::new(),
            at_node: false,
            fire_team: None,
            start_sight: None,
        };
        let teams = vec![
            mk_team("Staff", false, true, true, false, vec![([30.0, 0.0, 30.0], 0.0)]),
            mk_team("Ambassador", false, true, false, true, vec![([50.0, 0.0, 50.0], 0.0)]),
            mk_team("HiddenHos", false, false, true, true, vec![([40.0, 0.0, 40.0], 0.0)]),
            mk_team("NoStartTer", true, true, true, false, vec![]),
            mk_team("Guard", true, true, false, false, vec![([60.0, 0.0, 60.0], 0.0)]),
        ];
        let layout = Layout {
            landmarks: vec![
                Landmark { name: "lm0".into(), at: [20.0, 0.0, 20.0], primary: false },
                Landmark { name: "lm1".into(), at: [70.0, 0.0, 70.0], primary: true },
            ],
            vehicles: vec![
                Vehicle { name: "Truck".into(), icon_shown: true, primary: true, path: vec![[10.0, 0.0, 10.0], [90.0, 0.0, 10.0]], drive: Default::default() },
                Vehicle { name: "HiddenCar".into(), icon_shown: false, primary: false, path: vec![[10.0, 0.0, 20.0]], drive: Default::default() },
            ],
            ..Layout::default()
        };
        let mtd = MissionText {
            landmarks: vec![("lm1".into(), "Foyer".into(), "Danger.".into())],
            teams: vec![("Ambassador".into(), "Ambassador".into(), "Rescue him.".into())],
            vehicles: vec![("Truck".into(), "Fuel Truck".into(), "Route.".into())],
        };
        let groups = build_recon_groups(&teams, &layout, &mtd);
        // Hostages: primary Ambassador goes to front before secondary Staff; HiddenHos skipped
        assert_eq!(groups[0].iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Ambassador", "Staff"]);
        assert_eq!((groups[0][0].title.as_str(), groups[0][0].desc.as_str()), ("Ambassador", "Rescue him."));
        // Terrorists: Guard included, NoStartTer skipped
        assert_eq!(groups[1].iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Guard"]);
        // Landmarks + vehicles: primary Truck pushed to front, then primary lm1, then lm0; HiddenCar skipped
        assert_eq!(groups[2].iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Truck", "lm1", "lm0"]);
        assert!(groups[2][0].vehicle && groups[2][0].points.len() == 2);

        // Drawing checks: hidden when recon_shown is false, drawn when true (including vehicle connector bar)
        let tri = |c: Rgb| -> MarkModel { vec![([[-5.0, 0.0, 0.0], [5.0, 0.0, 0.0], [0.0, 0.0, 10.0]], c)] };
        let mut m = over(building());
        m.recon_groups = groups;
        m.recon_shown = [false; 3];
        m.marks.recon_hos[2] = tri([11, 0, 0]); // P=true, K=false (Ambassador)
        m.marks.vehicle[1] = tri([22, 0, 0]); // primary vehicle
        m.marks.link = vec![([[4.0, 0.0, 0.0], [4.0, 0.0, 1.0], [-4.0, 0.0, 1.0]], [255, 255, 255])];
        let mut t = colours();
        t.colours.insert(VEHICLE_LINK_COLOURS[1].to_string(), [154, 0, 0]);
        let fills = |out: &[Draw], c: Rgb| out.iter().filter(|d| matches!(d, Draw::Fill { colour, .. } if *colour == c)).count();
        assert_eq!(fills(&m.draws(&Default::default(), 0, &t), [11, 0, 0]), 0);
        m.recon_shown = [true, false, true];
        let out = m.draws(&Default::default(), 0, &t);
        assert!(fills(&out, [11, 0, 0]) > 0, "primary hostage marker drawn");
        assert!(fills(&out, [22, 0, 0]) > 0, "primary vehicle markers drawn");
        assert!(fills(&out, [154, 0, 0]) > 0, "primary vehicle connector bar drawn");
        // Another floor shows none of them
        m.change_floor(true);
        let up = m.draws(&Default::default(), 0, &t);
        assert_eq!(fills(&up, [11, 0, 0]) + fills(&up, [22, 0, 0]) + fills(&up, [154, 0, 0]), 0);
    }

    #[test]
    fn highlighted_recon_marker_blinks_with_the_same_timer_as_the_selected_waypoint() {
        let tri = |c: Rgb| -> MarkModel { vec![([[-5.0, 0.0, 0.0], [5.0, 0.0, 0.0], [0.0, 0.0, 10.0]], c)] };
        let mut m = over(building());
        m.recon_shown = [true, false, false];
        m.recon_groups[0] = vec![
            ReconMarker { name: "HosA".into(), title: "A".into(), desc: String::new(), primary: true, location_known: false, vehicle: false, points: vec![[30.0, 0.0, 30.0]] },
            ReconMarker { name: "HosB".into(), title: "B".into(), desc: String::new(), primary: false, location_known: false, vehicle: false, points: vec![[60.0, 0.0, 60.0]] },
        ];
        m.marks.recon_hos[2] = tri([11, 0, 0]); // HosA (primary=true, known=false)
        m.marks.recon_hos[0] = tri([33, 0, 0]); // HosB (primary=false, known=false)
        m.recon_highlight = Some((0, 0));
        let t = colours();
        let fills = |out: &[Draw], c: Rgb| out.iter().filter(|d| matches!(d, Draw::Fill { colour, .. } if *colour == c)).count();
        m.blink_shown = true;
        let on = m.draws(&Default::default(), 0, &t);
        assert!(fills(&on, [11, 0, 0]) > 0 && fills(&on, [33, 0, 0]) > 0);
        m.blink_shown = false;
        let off = m.draws(&Default::default(), 0, &t);
        assert_eq!(fills(&off, [11, 0, 0]), 0, "highlighted recon marker should blink off");
        assert!(fills(&off, [33, 0, 0]) > 0, "other recon markers stay drawn");
    }

    /// Two rooms side by side on floors at height 0: one on level 1, the next a stair room on levels 1 and 2,
    /// and past it a room on levels 2 and 3
    fn stairs() -> std::sync::Arc<crate::sht::Sht> {
        use crate::sht::{Area, FloorTri, Room, Sht};
        let room = |levels: &[f32], x: f32| Room {
            areas: vec![Area { levels: levels.to_vec(), floor_tris: vec![0], ..Area::default() }],
            floor_tris: vec![FloorTri::default()],
            bounds: [x, -10.0, -1000.0, x + 100.0, 200.0, 1000.0],
            ..Room::default()
        };
        std::sync::Arc::new(Sht { rooms: vec![room(&[1.0], 0.0), room(&[1.0, 2.0], 100.0), room(&[2.0, 3.0], 200.0)], links: Vec::new() })
    }

    fn fill_rects(out: &[Draw], c: Rgb) -> Vec<[f32; 4]> {
        out.iter().filter_map(|d| match d { Draw::Fill { rect, colour } if *colour == c => Some(*rect), _ => None }).collect()
    }

    /// Over the stair rooms, the red team's four markers and a long arrow
    fn marked(x: f32) -> PlanMap {
        let mut m = over(building());
        m.sht = Some(stairs());
        m.camera.target = [x, 0.0, 50.0];
        m.marks.waypoint[1] = [arrow([9, 0, 0]), arrow([9, 1, 0]), arrow([9, 2, 0]), arrow([9, 3, 0])];
        m.marks.waypoint[2] = [arrow([8, 0, 0]), arrow([8, 1, 0]), arrow([8, 2, 0]), arrow([8, 3, 0])];
        m.marks.arcs = [arrow([7, 0, 0]), arrow([7, 1, 0]), arrow([7, 2, 0])];
        m.marks.focus = arrow([6, 0, 0]);
        m.marks.flash_icon = arrow([5, 0, 0]);
        m.marks.link = connector();
        m
    }

    fn red(points: Vec<(V3, bool)>, marks: Vec<(bool, bool)>) -> [Route; 4] {
        let mut routes: [Route; 4] = Default::default();
        routes[1] = Route { points, marks, ..Route::default() };
        routes
    }

    // A marker is on one level: its room's one, or the first of its room's that is not the first of the room of the
    // record before it
    #[test]
    fn a_marker_on_a_stair_is_on_the_level_its_way_leads_to() {
        let mut m = marked(100.0);
        let routes = red(vec![([50.0, 0.0, 50.0], true), ([150.0, 0.0, 50.0], true)], vec![(false, false), (true, true)]);
        let t = colours();
        let on = |m: &PlanMap, c: Rgb| !fill_rects(&m.draws(&routes, 1, &t), c).is_empty();
        assert_eq!((on(&m, [9, 0, 0]), on(&m, [9, 3, 0])), (true, false), "level 1");
        m.shown = 1;
        m.camera.target = [100.0, 300.0, 50.0];
        assert_eq!((on(&m, [9, 0, 0]), on(&m, [9, 3, 0])), (false, true), "level 2, at its height");
        // With no record before it, the room's first level; a route point before it counts as the record before
        m.shown = 0;
        m.camera.target = [150.0, 0.0, 50.0];
        let lone = red(vec![([150.0, 0.0, 50.0], true)], vec![(false, false)]);
        assert!(!fill_rects(&m.draws(&lone, 1, &t), [9, 0, 0]).is_empty());
        let from_above = red(vec![([250.0, 0.0, 50.0], false), ([150.0, 0.0, 50.0], true)], vec![(false, false); 2]);
        assert!(!fill_rects(&m.draws(&from_above, 1, &t), [9, 0, 0]).is_empty(), "from a room on 2: level 1");
    }

    // A point added after the selected one takes its level from that one, not from the route points laid between
    #[test]
    fn an_added_waypoints_level_comes_from_the_selected_record() {
        let mut m = marked(150.0);
        let at = [150.0, 0.0, 50.0];
        let routes = red(vec![([50.0, 0.0, 50.0], true), ([250.0, 0.0, 50.0], false), (at, true)], vec![(false, false); 3]);
        m.note_added(1, at, Some([50.0, 0.0, 50.0]));
        let t = colours();
        let near = |m: &PlanMap| fill_rects(&m.draws(&routes, 1, &t), [9, 0, 0]).iter().filter(|r| (r[0] - (FRAME[0] + FRAME[2] / 2.0)).abs() < 40.0).count();
        assert_eq!(near(&m), 0, "it is on level 2");
        m.shown = 1;
        m.camera.target = [150.0, 300.0, 50.0];
        assert!(near(&m) > 0);
    }

    // The signs and the arcs' aim marker take their room's first level
    #[test]
    fn a_sign_and_an_aim_marker_take_their_rooms_first_level() {
        let mut m = marked(150.0);
        m.recon_shown = [true, false, false];
        m.recon_groups[0] = vec![ReconMarker { name: "H".into(), title: String::new(), desc: String::new(), primary: false, location_known: false, vehicle: false, points: vec![[250.0, 0.0, 50.0]] }];
        m.marks.recon_hos[0] = arrow([11, 0, 0]);
        let mut routes = red(vec![([50.0, 0.0, 50.0], true)], vec![(false, true)]);
        routes[1].posts = vec![Some((0, [250.0, 0.0, 50.0]))];
        let t = colours();
        let on = |m: &PlanMap, c: Rgb| !fill_rects(&m.draws(&routes, 1, &t), c).is_empty();
        assert_eq!((on(&m, [11, 0, 0]), on(&m, [6, 0, 0])), (false, false), "not on level 1");
        m.shown = 1;
        m.camera.target = [150.0, 300.0, 50.0];
        assert_eq!((on(&m, [11, 0, 0]), on(&m, [6, 0, 0])), (true, true), "on level 2");
    }

    // The selected marker's picture blinks with it
    #[test]
    fn the_selected_waypoints_room_icon_blinks_with_it() {
        let mut m = marked(50.0);
        m.doorways = vec![Doorway { face: Vec::new(), rooms: [1, 2], centre: [60.0, 0.0, 50.0], facing: [1.0, 0.0, 0.0], automatic: false }];
        let sht = m.sht.as_mut().unwrap();
        std::sync::Arc::get_mut(sht).unwrap().rooms[0].name = "1".into();
        m.past = vec![[[70.0, 0.0, 50.0], [40.0, 0.0, 50.0]]].into();
        let mut routes = red(vec![([50.0, 0.0, 50.0], true)], vec![(false, true)]);
        routes[1].room_actions = vec![Some(RoomAction::Flash)];
        m.select(1, Some(0));
        let t = colours();
        assert!(!fill_rects(&m.draws(&routes, 1, &t), [5, 0, 0]).is_empty());
        m.blink_shown = false;
        assert!(fill_rects(&m.draws(&routes, 1, &t), [5, 0, 0]).is_empty());
    }

    // The marker turns to the next record, a route point too, on the flat and only from 1 away
    #[test]
    fn a_marker_faces_the_next_record_of_its_plan() {
        let mut m = marked(50.0);
        // Longer than it is wide, so that the drawn shape says which way it points
        m.marks.waypoint[1][0] = vec![([[0.0, 0.0, 40.0], [5.0, 0.0, 0.0], [-5.0, 0.0, 0.0]], [9, 0, 0])];
        let t = colours();
        let wide = |second: V3| {
            let routes = red(vec![([50.0, 0.0, 50.0], true), (second, false), ([50.0, 0.0, 95.0], true)], vec![(false, false), (false, false), (true, true)]);
            let rects = fill_rects(&m.draws(&routes, 1, &t), [9, 0, 0]);
            let right = rects.iter().map(|r| r[0] + r[2]).fold(f32::MIN, f32::max);
            let left = rects.iter().map(|r| r[0]).fold(f32::MAX, f32::min);
            (right - left, rects.len() as f32)
        };
        let (width, rows) = wide([80.0, 0.0, 50.0]);
        assert!(width > rows, "the route point lies to the side: {width} by {rows}");
        let (width, rows) = wide([50.5, 0.0, 50.0]);
        assert!(rows > width, "under 1 away it keeps its own turn: {width} by {rows}");
    }

    // The 3D view: the rooms, and of the selected record alone its marker, aim marker and picture, whatever level
    // is shown
    #[test]
    fn the_3d_view_draws_the_selected_record_alone() {
        let mut m = marked(100.0);
        m.recon_groups[0] = vec![ReconMarker { name: "H".into(), title: String::new(), desc: String::new(), primary: false, location_known: false, vehicle: false, points: vec![[60.0, 0.0, 50.0]] }];
        m.marks.recon_hos[0] = arrow([11, 0, 0]);
        let mut routes = red(vec![([30.0, 0.0, 50.0], true), ([150.0, 0.0, 50.0], true)], vec![(false, true), (true, true)]);
        routes[1].posts = vec![Some((0, [40.0, 0.0, 40.0])), Some((0, [90.0, 0.0, 40.0]))];
        routes[2] = Route { points: vec![([80.0, 0.0, 50.0], true)], marks: vec![(false, false)], ..Route::default() };
        m.select(1, Some(1));
        m.camera.set_3d(true);
        let t = colours();
        let out = m.draws(&routes, 1, &t);
        let count = |c: Rgb| fill_rects(&out, c).len();
        assert!(count([9, 3, 0]) > 0, "the selected marker, on the other level: {out:?}");
        assert!(count([7, 0, 0]) > 0 && count([6, 0, 0]) > 0, "its arc and aim marker");
        assert_eq!((count([9, 1, 0]), count([8, 0, 0]), count([11, 0, 0]), count(t.colour(Some("RSC_PMAP_RED_PATH")))), (0, 0, 0, 0));
        // One arc only: the other waypoint's is not drawn
        let alone = {
            let mut one = routes.clone();
            one[1].posts[0] = None;
            fill_rects(&m.draws(&one, 1, &t), [7, 0, 0]).len()
        };
        assert_eq!(count([7, 0, 0]), alone);
        // Nothing selected: the rooms alone
        m.selected[1] = None;
        let out = m.draws(&routes, 1, &t);
        assert!(out.iter().all(|d| !matches!(d, Draw::Fill { colour: [9 | 8 | 7 | 6, _, _], .. })));
    }

    // A mission action's picture is the nearest mission object's model: in the 3D view only, and it blinks
    #[test]
    fn a_mission_action_shows_the_nearest_objects_model_in_3d_only() {
        let mut m = marked(50.0);
        let object = |file: &str, x: f32| PlanObject { model: Some(file.into()), at: [x, 0.0, 50.0], turn: [0.0, 0.0, 0.0, 1.0] };
        m.object_models = vec![object("far.rob", 90.0), object("near.rob", 55.0)];
        let mut routes = red(vec![([50.0, 0.0, 50.0], true)], vec![(false, true)]);
        routes[1].room_actions = vec![Some(RoomAction::Object)];
        m.select(1, Some(0));
        let t = colours();
        let models = |m: &PlanMap| {
            m.draws(&routes, 1, &t).iter().filter_map(|d| match d { Draw::Level3d { objects, .. } => Some(objects.clone()), _ => None }).flatten().collect::<Vec<_>>()
        };
        assert!(models(&m).is_empty(), "nothing on the flat map");
        m.camera.set_3d(true);
        assert_eq!(models(&m), [object("near.rob", 55.0)]);
        m.blink_shown = false;
        assert!(models(&m).is_empty());
    }

    // Each team's sign is at one of its places, each as often as another, the same one for one planning; a place in
    // no room gives no sign
    #[test]
    fn a_teams_sign_is_at_one_of_its_places_drawn_evenly() {
        use crate::mission::{Layout, MissionText, Team};
        let team = |name: &str, xs: &[f32]| Team { name: name.into(), terrorists: false, location_known: true, icon_shown: true, active: true, first_member_terrorist: false, members: Vec::new(), starts: xs.iter().map(|&x| ([x, 0.0, 0.0], 0.0)).collect(), plan: Default::default(), reactions: Vec::new(), at_node: false, fire_team: None, start_sight: None };
        let teams = vec![team("three", &[1.0, 2.0, 3.0]), team("lost", &[9.0])];
        let signs = |seed: u64| build_recon_groups_drawn(&teams, &Layout::default(), &MissionText::default(), seed, |p| p[0] < 9.0);
        let mut seen = [0; 3];
        for seed in 0..600u64 {
            let groups = signs(seed);
            assert_eq!(groups[0].len(), 1, "a place in no room has no entry");
            seen[groups[0][0].points[0][0] as usize - 1] += 1;
            assert_eq!(signs(seed), groups, "one planning keeps its signs");
        }
        assert!(seen.iter().all(|&n| n > 150), "{seen:?}");
    }

    // With the setting on, the 3D view keeps every team's route, markers and signs; the mission object shows either way
    #[test]
    fn the_3d_view_keeps_every_route_and_sign_when_asked() {
        let mut m = marked(50.0);
        m.recon_groups[0] = vec![ReconMarker { name: "H".into(), title: String::new(), desc: String::new(), primary: false, location_known: false, vehicle: false, points: vec![[60.0, 0.0, 50.0]] }];
        m.marks.recon_hos[0] = arrow([11, 0, 0]);
        m.object_models = vec![PlanObject { model: Some("a.rob".into()), at: [55.0, 0.0, 50.0], turn: [0.0, 0.0, 0.0, 1.0] }];
        let mut routes = red(vec![([30.0, 0.0, 50.0], true), ([80.0, 0.0, 50.0], true)], vec![(false, true), (false, false)]);
        routes[1].room_actions = vec![Some(RoomAction::Object), None];
        routes[2] = Route { points: vec![([90.0, 0.0, 80.0], true)], marks: vec![(false, false)], ..Route::default() };
        m.select(1, Some(0));
        m.camera.set_3d(true);
        let t = colours();
        let out = m.draws_pointing(FRAME, &routes, 1, &t, false, true);
        let count = |c: Rgb| fill_rects(&out, c).len();
        assert!(count([9, 1, 0]) > 0 && count([9, 0, 0]) > 0 && count([8, 0, 0]) > 0 && count([11, 0, 0]) > 0, "{out:?}");
        assert!(count(t.colour(Some("RSC_PMAP_RED_PATH"))) > 0, "the connectors");
        assert!(out.iter().any(|d| matches!(d, Draw::Level3d { objects, .. } if objects.len() == 1)), "the object too");
    }

    // A point of a plan that stands in no room is still drawn, on the floor its height says
    #[test]
    fn a_waypoint_in_no_room_is_still_drawn() {
        let m = marked(50.0);
        let routes = red(vec![([50.0, 0.0, 1500.0], true)], vec![(false, false)]);
        assert_eq!(m.record_levels(1, &routes[1].points), [Some(0)]);
    }
}
