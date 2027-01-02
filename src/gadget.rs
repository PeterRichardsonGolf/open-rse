//! Gadgets: what a plan's kit gives besides guns and grenades (`data/kit/ex_*.eq`), and the rules
//! for using them that need no level: the inventory and what is selected, the heartbeat sensor's
//! blips, the timed actions on a mission's objects, and the zoom and night-vision settings.
//! `sim/gadgets.rs` carries them out in the game.
//!
//! What the data says: each item's type, name, encumbrance, pictures and (for a charge) its
//! model and explosion class, and the binoculars' zooms; a mission's `.mdf` lists its objective
//! objects (`"Disarm Bomb"`, `"bomb"`, its model, where it is); locked doors come from the map's
//! door flags (0x8) and the mission file's `DoorStates` block, picked by holding use (or fire with
//! a lockpick kit in hand) in `4.0 * 100 / electronics` seconds (halved when carrying a lockpick
//! kit).

use std::rc::Rc;

use crate::equipment::{ChargeKind, DropKind, ItemDef, ItemKind};

pub type V3 = [f32; 3];

/// How far the heartbeat sensor reaches, in map units (100 to the meter). Ours: the data has no
/// range for it.
pub const SENSOR_RANGE: f32 = 2000.0;
/// How near a player must be to an objective object to work on it, in map units
pub const OBJECT_REACH: f32 = 180.0;
/// How far a charge can be put from the player, in map units
pub const PLACE_REACH: f32 = 250.0;
/// Seconds to put a charge down
pub const PLACE_SECONDS: f32 = 1.5;
/// How far along the look from the eye a breaching charge's door leaf is looked for
pub const BREACH_REACH: f32 = 125.0;
/// Seconds a breaching charge takes at a Demolitions of 100: less skill takes as much longer
pub const BREACH_SECONDS: f32 = 4.0;
/// Seconds that must have passed since a man's last C4 or claymore fire for the next
pub const FIRE_WAIT: f32 = 4.0;
/// The mission clock a man's last such fire counts as at the start
pub const FIRST_FIRE_FROM: f32 = 1.0;
/// The ground a charge or mine goes on is looked for straight down from this far ahead of the eye
pub const GROUND_AHEAD: f32 = 30.0;
/// And this far down
pub const GROUND_DOWN: f32 = 250.0;
/// The least a face's normal points up for it to take one
pub const GROUND_NORMAL_Y: f32 = 0.775398;
/// The seconds it takes while no motion plays
pub const NO_MOTION_SECONDS: f32 = 1.0;
pub use crate::door::{PICK_SECONDS, pick_seconds};
/// A claymore's reach and its half-angle in degrees, and a proximity mine's reach, in map units
pub const CLAYMORE_REACH: f32 = 500.0;
pub const CLAYMORE_HALF_ANGLE: f32 = 60.0;
pub const PROXIMITY_REACH: f32 = 250.0;
/// By the original's rules: how near a person sets a mine off, in all three directions, how old it must be by then, in
/// seconds, and how much of the line from his eyes to it must be clear
pub const MINE_REACH: f32 = 300.0;
pub const MINE_ARMS: f32 = 3.5;
pub const MINE_LINE: f32 = 0.9;

/// One kind of item carried, and how many are left (a sensor or a kit is not used up)
#[derive(Clone, Debug)]
pub struct Item {
    pub def: Rc<ItemDef>,
    pub left: u32,
    /// The device of this record that is out, not yet gone off (`Placed::id`)
    pub out: Option<u32>,
}

/// Normal view angle in radians used for zoom transitions
pub const NORMAL_VIEW_RAD: f32 = 1.8;
/// Seconds per radian of angle change while the zoom view moves
pub const ZOOM_TIME_PER_RAD: f32 = 0.25;
/// Greatest zoom factor an AI operative asks for (stops at the first factor over 10.0)
pub const AI_ZOOM_MAX: f32 = 10.0;

/// View angle in radians for a zoom `factor` (`<= 1.0` returns `NORMAL_VIEW_RAD`)
pub fn view_angle(factor: f32) -> f32 {
    if factor <= 1.0 {
        NORMAL_VIEW_RAD
    } else {
        2.0 * ((NORMAL_VIEW_RAD / 2.0).tan() / factor).atan()
    }
}

/// Magnification corresponding to view `angle` in radians
pub fn angle_factor(angle: f32) -> f32 {
    if angle >= NORMAL_VIEW_RAD {
        1.0
    } else {
        ((NORMAL_VIEW_RAD / 2.0).tan() / (angle / 2.0).tan()).max(1.0)
    }
}

/// Straight-line duration in seconds for a view move from `from_angle` to `to_angle` (radians)
pub fn zoom_transition_seconds(from_angle: f32, to_angle: f32) -> f32 {
    (to_angle - from_angle).abs() * ZOOM_TIME_PER_RAD
}

/// Target zoom factor an AI man wants for a gun with `scope` factors when his scope-up flag is
/// `raised`: last factor from the start that is `<= 10.0` (stopping at the first `> 10.0`), or 1.0
pub fn ai_want_zoom(scope: &[f32], raised: bool) -> f32 {
    if !raised {
        return 1.0;
    }
    let mut want = 1.0;
    for &z in scope {
        if z > AI_ZOOM_MAX {
            break;
        }
        want = z;
    }
    want
}

/// What one player carries of the gadgets, which is in hand, and how they see
#[derive(Clone, Debug)]
pub struct Loadout {
    pub items: Vec<Item>,
    /// The item in hand, among `items`, or none with the gun (or a grenade) out
    pub selected: Option<usize>,
    /// Night vision is on
    pub night: bool,
    /// The plan's order of its items (grenades too), by lowercase simulation name, which the
    /// inventory window places them by; empty when the kit did not come from a plan
    pub order: Vec<String>,
    /// The zoom step: 0 for none, then 1 for the first of the scope's (or the binoculars') zooms
    pub zoom: usize,
    /// Direction of the zoom cycle: false = stepping up, true = stepping back down
    pub zoom_down: bool,
    /// Current view angle in radians (lerped linearly toward `zoom_target`)
    pub zoom_angle: f32,
    pub zoom_start: f32,
    pub zoom_target: f32,
    pub zoom_elapsed: f32,
    pub zoom_duration: f32,
}

impl Default for Loadout {
    fn default() -> Loadout {
        Loadout {
            items: Vec::new(),
            selected: None,
            night: false,
            order: Vec::new(),
            zoom: 0,
            zoom_down: false,
            zoom_angle: NORMAL_VIEW_RAD,
            zoom_start: NORMAL_VIEW_RAD,
            zoom_target: NORMAL_VIEW_RAD,
            zoom_elapsed: 0.0,
            zoom_duration: 0.0,
        }
    }
}

impl Loadout {
    pub fn new(items: &[(Rc<ItemDef>, u32)]) -> Loadout {
        Loadout { items: items.iter().map(|(def, n)| Item { def: def.clone(), left: *n, out: None }).collect(), ..Loadout::default() }
    }

    /// The item in hand
    pub fn in_hand(&self) -> Option<&Item> {
        self.items.get(self.selected?)
    }

    pub fn kind(&self) -> Option<ItemKind> {
        self.in_hand().map(|i| i.def.kind)
    }

    /// How many of a kind of item are carried
    pub fn count(&self, kind: ItemKind) -> u32 {
        self.items.iter().filter(|i| i.def.kind == kind).map(|i| i.left).sum()
    }

    /// The inventory's second item key: with nothing in hand takes out the first item that has
    /// any left; with one in hand, the next; after the last, puts it away (the gun). Returns
    /// whether something is in hand now. Binoculars start zoomed in.
    pub fn select_next(&mut self) -> bool {
        let from = self.selected.map_or(0, |s| s + 1);
        self.selected = (from..self.items.len()).find(|&k| self.items[k].left > 0);
        self.sync_item_zoom();
        self.selected.is_some()
    }

    /// Takes out the first item of a kind, if any is carried
    pub fn select_kind(&mut self, kind: ItemKind) -> bool {
        self.selected = self.items.iter().position(|i| i.def.kind == kind && i.left > 0);
        self.sync_item_zoom();
        self.selected.is_some()
    }

    /// Has the item at `at` in hand, or none, as the server says
    pub fn take_out(&mut self, at: Option<usize>) {
        let at = at.filter(|&k| k < self.items.len());
        if self.selected != at {
            self.selected = at;
            match at {
                Some(_) => self.sync_item_zoom(),
                None => self.reset_zoom(),
            }
        }
    }

    /// Puts the item away
    pub fn put_away(&mut self) {
        let was_item = self.selected.is_some();
        self.selected = None;
        if was_item {
            self.reset_zoom();
        }
    }

    /// Syncs zoom state when changing the item in hand: binoculars start at their first factor,
    /// anything else resets to normal view (index 0, direction up)
    fn sync_item_zoom(&mut self) {
        self.zoom_down = false;
        let binoc = self.in_hand().filter(|i| i.def.kind == ItemKind::Binoculars).map(|i| (!i.def.zooms.is_empty(), i.def.zooms.first().copied().unwrap_or(1.0)));
        if let Some((has_zooms, factor)) = binoc {
            self.zoom = usize::from(has_zooms);
            self.snap_zoom_angle(view_angle(factor));
        } else {
            self.zoom = 0;
            self.snap_zoom_angle(NORMAL_VIEW_RAD);
        }
    }

    fn snap_zoom_angle(&mut self, angle: f32) {
        self.zoom_angle = angle;
        self.zoom_start = angle;
        self.zoom_target = angle;
        self.zoom_elapsed = 0.0;
        self.zoom_duration = 0.0;
    }

    fn begin_zoom_move(&mut self, scope: &[f32], instant: bool) {
        let target = view_angle(self.target_magnification(scope));
        if instant {
            self.snap_zoom_angle(target);
            return;
        }
        let dur = zoom_transition_seconds(self.zoom_angle, target);
        self.zoom_start = self.zoom_angle;
        self.zoom_target = target;
        self.zoom_elapsed = 0.0;
        self.zoom_duration = dur;
        if dur <= 0.0 {
            self.zoom_angle = target;
        }
    }

    /// Resets zoom immediately to normal view (index 0, direction up) on item change or takeover
    pub fn reset_zoom(&mut self) {
        self.zoom = 0;
        self.zoom_down = false;
        self.snap_zoom_angle(NORMAL_VIEW_RAD);
    }

    /// Whether the zoom view is still moving between angles
    pub fn zoom_moving(&self) -> bool {
        self.zoom_elapsed < self.zoom_duration
    }

    /// The seconds the zoom view has still to move (0 when it is still)
    pub fn zoom_seconds_left(&self) -> f32 {
        (self.zoom_duration - self.zoom_elapsed).max(0.0)
    }

    /// Whether the zoom view is still closing in toward a narrower angle
    pub fn zoom_closing(&self) -> bool {
        self.zoom_moving() && self.zoom_target < self.zoom_start
    }

    /// Advances the linear zoom angle move by `dt` seconds
    pub fn step_zoom(&mut self, dt: f32) {
        if self.zoom_elapsed < self.zoom_duration {
            self.zoom_elapsed = (self.zoom_elapsed + dt).min(self.zoom_duration);
            let t = if self.zoom_duration > 0.0 { self.zoom_elapsed / self.zoom_duration } else { 1.0 };
            self.zoom_angle = self.zoom_start + (self.zoom_target - self.zoom_start) * t;
        }
    }

    /// Gives one of the first item of `kind` back (a charge taken off a door)
    pub fn give_back(&mut self, kind: ItemKind) {
        if let Some(i) = self.items.iter_mut().find(|i| i.def.kind == kind) {
            i.left += 1;
        }
    }

    /// Uses one of the item in hand up (a charge)
    pub fn spend(&mut self) {
        if let Some(i) = self.selected.and_then(|s| self.items.get_mut(s)) {
            i.left = i.left.saturating_sub(1);
        }
    }

    /// The device `id` has gone off: its record's count drops by one and it has none out
    pub fn device_gone(&mut self, id: u32) {
        let Some(i) = self.items.iter().position(|i| i.out == Some(id)) else { return };
        self.items[i].out = None;
        self.items[i].left = self.items[i].left.saturating_sub(1);
        if self.items[i].left == 0 && self.selected == Some(i) {
            self.put_away();
        }
    }

    /// The zoom steps in use: the binoculars' when they are in hand, else the gun's scope's
    pub fn zoom_levels(&self, scope: &[f32]) -> Vec<f32> {
        match self.in_hand() {
            Some(i) if i.def.kind == ItemKind::Binoculars => i.def.zooms.clone(),
            Some(_) => Vec::new(),
            None => scope.to_vec(),
        }
    }

    /// A tap of the zoom button: steps up and back down the list (1, 3, 12, 3, 1) and reverses if
    /// pressed while the view is still closing in. Binoculars step up and back down their own list.
    pub fn cycle_zoom(&mut self, scope: &[f32]) {
        let n = self.zoom_levels(scope).len();
        if n == 0 {
            self.zoom = 0;
            self.zoom_down = false;
            self.begin_zoom_move(scope, false);
            return;
        }
        let closing = self.zoom_closing();
        if self.kind() == Some(ItemKind::Binoculars) {
            // Binoculars step through their carried zoom factors
            let cur = self.zoom.clamp(1, n) - 1;
            let next = if closing {
                if !self.zoom_down {
                    if cur > 0 { cur - 1 } else { n - 1 }
                } else if cur + 1 < n {
                    cur + 1
                } else {
                    n.saturating_sub(2)
                }
            } else if !self.zoom_down {
                if cur + 1 < n {
                    cur + 1
                } else {
                    self.zoom_down = true;
                    n.saturating_sub(2)
                }
            } else if cur > 0 {
                cur - 1
            } else {
                self.zoom_down = false;
                if n >= 2 { 1 } else { 0 }
            };
            self.zoom = next + 1;
        } else {
            let total = n + 1;
            let cur = self.zoom.min(total - 1);
            if closing {
                if !self.zoom_down {
                    self.zoom = if cur > 0 { cur - 1 } else { total - 1 };
                } else {
                    self.zoom = if cur + 1 < total { cur + 1 } else { total.saturating_sub(2) };
                }
            } else if !self.zoom_down {
                if cur + 1 < total {
                    self.zoom = cur + 1;
                } else {
                    self.zoom_down = true;
                    self.zoom = total.saturating_sub(2);
                }
            } else if cur > 0 {
                self.zoom = cur - 1;
            } else {
                self.zoom_down = false;
                self.zoom = if total >= 2 { 1 } else { 0 };
            }
        }
        self.begin_zoom_move(scope, false);
    }

    /// The first step of the list: the gun's first factor, the binoculars' first, whatever step it was at and which way the cycle
    /// was going. Nothing moves when it is the step it is at.
    pub fn zoom_first(&mut self, scope: &[f32]) {
        if self.zoom_levels(scope).is_empty() || (self.zoom == 1 && !self.zoom_down) {
            return;
        }
        self.zoom = 1;
        self.zoom_down = false;
        self.begin_zoom_move(scope, false);
    }

    /// One step up the zoom list (a wheel notch or the pad's d-pad), stopping at the last: no wrap
    /// and no turning back. The view moves as it does for the zoom button's step.
    pub fn zoom_in(&mut self, scope: &[f32]) {
        self.zoom_by(scope, true);
    }

    /// One step down the zoom list, stopping at the first (the gun's 1, the binoculars' first factor)
    pub fn zoom_out(&mut self, scope: &[f32]) {
        self.zoom_by(scope, false);
    }

    fn zoom_by(&mut self, scope: &[f32], up: bool) {
        let n = self.zoom_levels(scope).len();
        if n == 0 {
            return;
        }
        // A gun's index 0 is the normal view, the binoculars' list starts at index 1
        let (lowest, highest) = if self.kind() == Some(ItemKind::Binoculars) { (1, n) } else { (0, n) };
        let cur = self.zoom.clamp(lowest, highest);
        let next = if up { (cur + 1).min(highest) } else { cur.saturating_sub(1).max(lowest) };
        if next == self.zoom {
            return;
        }
        self.zoom = next;
        self.zoom_down = !up;
        self.begin_zoom_move(scope, false);
    }

    /// Legacy instant wrap-around zoom cycle used for pre-version-73 recordings
    pub fn cycle_zoom_legacy(&mut self, scope: &[f32]) {
        let n = self.zoom_levels(scope).len();
        if n == 0 {
            self.zoom = 0;
        } else if self.kind() == Some(ItemKind::Binoculars) {
            self.zoom = self.zoom % n + 1;
        } else {
            self.zoom = (self.zoom + 1) % (n + 1);
        }
        self.zoom_down = false;
        self.begin_zoom_move(scope, true);
    }

    /// The zoom button let go with hold-to-zoom on: back to no zoom (the binoculars keep theirs)
    pub fn release_zoom(&mut self) {
        if self.kind() != Some(ItemKind::Binoculars) {
            self.zoom = 0;
            self.zoom_down = false;
            self.begin_zoom_move(&[], false);
        }
    }

    /// Target magnification for the current zoom step: 1 for none
    pub fn target_magnification(&self, scope: &[f32]) -> f32 {
        let levels = self.zoom_levels(scope);
        match self.zoom {
            0 => 1.0,
            z => levels.get(z - 1).copied().unwrap_or(1.0),
        }
    }

    /// How much the view is magnified now: smoothly interpolated while moving, exact target when settled
    pub fn magnification(&self, scope: &[f32]) -> f32 {
        if self.zoom_moving() {
            angle_factor(self.zoom_angle)
        } else {
            self.target_magnification(scope)
        }
    }

    /// Night vision on or off
    pub fn toggle_night(&mut self) {
        self.night = !self.night;
    }
}

/// The field of view (degrees) after magnifying a view of `fov` by `factor`: the visible width
/// shrinks by the factor, so the tangent of the half angle does
pub fn zoomed_fov(fov: f32, factor: f32) -> f32 {
    if factor <= 1.0 {
        return fov;
    }
    2.0 * ((fov.to_radians() / 2.0).tan() / factor).atan().to_degrees()
}

/// A heartbeat on the sensor: where it is across (to the right) and ahead of the carrier, in
/// map units, and how far
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blip {
    pub right: f32,
    pub ahead: f32,
    pub dist: f32,
    /// A terrorist (shown red), else a hostage (shown green)
    pub hostile: bool,
}

/// The heartbeats among `targets` (where each is, and whether a terrorist) within `range` of
/// `origin`, as the sensor shows them to a carrier facing `forward` (a unit vector on the
/// ground, x and z) with `right` beside it. The nearest first.
pub fn blips(origin: V3, forward: [f32; 2], right: [f32; 2], targets: &[(V3, bool)], range: f32) -> Vec<Blip> {
    let mut out: Vec<Blip> = targets.iter().filter_map(|&(at, hostile)| {
        let (dx, dz) = (at[0] - origin[0], at[2] - origin[2]);
        let dist = (dx * dx + dz * dz).sqrt();
        (dist <= range).then(|| Blip { right: dx * right[0] + dz * right[1], ahead: dx * forward[0] + dz * forward[1], dist, hostile })
    }).collect();
    out.sort_by(|a, b| a.dist.total_cmp(&b.dist));
    out
}

/// What the destruction of an objective object does, from its `.mso`: the effect word ("large explosion", "none") and the
/// sound heard
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Destroyed {
    pub effect: String,
    pub sound: Option<String>,
    /// The word for how tough it is: "light", "medium", "heavy", "extraheavy", any other never destroyed
    pub category: String,
    /// The sound a bullet striking it makes
    pub hit_sound: Option<String>,
}

/// What play has done to an objective object
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wear {
    /// The damage taken off its destroy points
    pub taken: u32,
    /// Destroyed, and so out of the world
    pub gone: bool,
}

/// An objective object of a mission (`.mdf`'s "Mission Objective Objects"), with the work done
#[derive(Clone, Debug, PartialEq)]
pub struct MissionObject {
    /// What is done to it: "Disarm Bomb", "Plant Bug", "Place Camera", "Deactivate Security",
    /// "Download Files", "Place Explosives", "Disarm Gun" or "Switch"
    pub action: String,
    /// The name the objectives and plans give it: "bomb", "Switch"
    pub name: String,
    pub model: String,
    pub pos: V3,
    /// How it is turned, as the file gives it: a quaternion (x, y, z, w). CL08's second jet and
    /// both Cessnas are turned half round about the up axis.
    pub turn: [f32; 4],
    /// The objects it works on (a switch's mines), by name
    pub linked: Vec<String>,
    pub done: bool,
    /// Seconds the work takes at the least, from the object's `.mso` (`Minimum Time`); none when
    /// the file is not there
    pub minimum: Option<f32>,
    /// Skill named by the object's `.mso` (`Skill required`: demolitions or electronics)
    pub skill: Option<crate::mission::MsoSkill>,
    /// Whether this object is active and can be worked (starts false for `~Manipulate` objects)
    pub active: bool,
    /// Sound played when this object is completed (`.mso` `Objective completed sound`)
    pub done_sound: Option<String>,
    /// What destroying it does
    pub destroyed: Destroyed,
    /// What play has done to it
    pub wear: Wear,
    /// The kind its `.mso` names ("Deactivate Security"), which an order to work it asks for; none when the
    /// file is not there
    pub mso_type: Option<String>,
    /// What the use key's line meets of it; none when its files are not there
    pub body: Option<Body>,
}

/// The shape the use key's line meets, by the `.mso`'s 3D collision word
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// The model's box, turned as the object is
    Box,
    /// An upright cylinder on the object's place: half the larger side of the model's box wide, as high as the box
    Cylinder,
    /// The model's own faces
    Faces,
    /// Nothing: the key never finds it
    Never,
}

/// An objective object's body: its shape and its model's box and faces, in the model's own space
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub shape: Shape,
    pub lo: V3,
    pub hi: V3,
    pub faces: Vec<[V3; 3]>,
}

/// Where the use key's line meets an object
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Met {
    /// This far along
    At(f32),
    /// Over a cylinder's end, which counts as this far along for the use key, and where the line truly meets that end
    End(f32, f32),
}

/// The use key's line meets the top or the base of a cylinder this much nearer than that end's middle is to where it meets it
const CYLINDER_END: f32 = 5.0;

impl Body {
    /// From an object's `.mso` file: its 3D collision word, and the box and faces of its model, read by `model`
    fn read(mso: &[u8], model: impl Fn(&str) -> Option<crate::map::Model>) -> Option<Body> {
        let file = crate::mso::read(mso).ok()?;
        let shape = match file.collision_3d.to_ascii_lowercase().as_str() {
            "box" => Shape::Box,
            "sphere" | "cylinder" => Shape::Cylinder,
            "polygon" => Shape::Faces,
            _ => Shape::Never,
        };
        let model = model(&file.model_before)?;
        let mut faces = Vec::new();
        for object in &model.geometries.objects {
            let at = |i: u32| object.vertices.get(i as usize).map(|v| [v.x, v.y, v.z]);
            for f in object.object_datas.iter().flat_map(|d| &d.faces.face_indices) {
                if let (Some(a), Some(b), Some(c)) = (at(f.0.into()), at(f.1.into()), at(f.2.into())) {
                    faces.push([a, b, c]);
                }
            }
        }
        let corners = || faces.iter().flatten();
        let end = |k: usize, pick: fn(f32, f32) -> f32| corners().map(|v| v[k]).reduce(pick);
        let (lo, hi) = ([end(0, f32::min)?, end(1, f32::min)?, end(2, f32::min)?], [end(0, f32::max)?, end(1, f32::max)?, end(2, f32::max)?]);
        Some(Body { shape, lo, hi, faces })
    }
}

/// `v` turned as the quaternion `q` says, or back
fn turned(q: [f32; 4], v: V3, back: bool) -> V3 {
    let [x, y, z, w] = q;
    let m = [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w)],
        [2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w)],
        [2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y)],
    ];
    std::array::from_fn(|k| if back { (0..3).map(|j| m[k][j] * v[j]).sum() } else { (0..3).map(|j| m[j][k] * v[j]).sum() })
}

impl MissionObject {
    /// Whether it can be worked now: its turn has come, it is not done, and it is still there
    pub fn workable(&self) -> bool {
        self.active && !self.done && !self.wear.gone
    }

    /// Where the use key's line is aimed: the middle of the model's box, else the object's place
    pub fn middle(&self) -> V3 {
        let Some(b) = &self.body else { return self.pos };
        let m = turned(self.turn, std::array::from_fn(|k| (b.lo[k] + b.hi[k]) * 0.5), false);
        std::array::from_fn(|k| self.pos[k] + m[k])
    }

    /// How far along the line from `eye` toward `dir` (a unit vector) its body is met. Over the top or under the base of a
    /// cylinder the number is not that distance but `CYLINDER_END` less than from there to the middle of that end: it then
    /// counts as nearer than a face in front of it
    pub fn met_at(&self, eye: V3, dir: V3) -> Option<Met> {
        let b = self.body.as_ref()?;
        let from: V3 = std::array::from_fn(|k| eye[k] - self.pos[k]);
        match b.shape {
            Shape::Never => None,
            Shape::Box => {
                let (o, d) = (turned(self.turn, from, true), turned(self.turn, dir, true));
                let (mut near, mut far) = (f32::MIN, f32::MAX);
                for k in 0..3 {
                    if d[k].abs() < 1e-6 {
                        if o[k] < b.lo[k] || o[k] > b.hi[k] {
                            return None;
                        }
                        continue;
                    }
                    let (a, c) = ((b.lo[k] - o[k]) / d[k], (b.hi[k] - o[k]) / d[k]);
                    (near, far) = (near.max(a.min(c)), far.min(a.max(c)));
                }
                (near <= far && far >= 0.0).then_some(Met::At(near))
            }
            Shape::Faces => {
                let (o, d) = (turned(self.turn, from, true), turned(self.turn, dir, true));
                b.faces.iter().filter_map(|f| crate::combat::ray_triangle(o, d, f[0], f[1], f[2])).filter(|t| *t >= 0.0).min_by(f32::total_cmp).map(Met::At)
            }
            Shape::Cylinder => {
                let radius = (b.hi[0] - b.lo[0]).max(b.hi[2] - b.lo[2]) * 0.5;
                let height = b.hi[1] - b.lo[1];
                let across = dir[0] * dir[0] + dir[2] * dir[2];
                if across < 1e-6 || from[0] * dir[0] + from[1] * dir[1] + from[2] * dir[2] > 0.0 {
                    return None;
                }
                let t = -(from[0] * dir[0] + from[2] * dir[2]) / across;
                let y = from[1] + dir[1] * t;
                let gap = |t: f32| (from[0] + dir[0] * t).hypot(from[2] + dir[2] * t);
                if (0.0..=height).contains(&y) {
                    return (gap(t) <= radius).then_some(Met::At(t));
                }
                let end = if y > height { height } else { 0.0 };
                let along = (end - from[1]) / dir[1];
                let gap = gap(along);
                (gap <= radius).then_some(Met::End(gap - CYLINDER_END, along))
            }
        }
    }

    /// The kit matching this object's `.mso` skill (for halving work time and FIRE-with-kit use)
    pub fn matching_kit(&self) -> Option<ItemKind> {
        match self.skill {
            Some(crate::mission::MsoSkill::Demolitions) => Some(ItemKind::DemolitionsKit),
            Some(crate::mission::MsoSkill::Electronics) => Some(ItemKind::ElectronicsKit),
            None => None,
        }
    }

    /// Seconds to work this object: `100 / skill + Minimum Time`, halved when carrying the matching
    /// kit (in hand or not). A Switch takes 0 s. With no skill in `.mso`, Minimum Time alone.
    pub fn work_seconds(&self, demolitions: f32, electronics: f32, has_demo_kit: bool, has_elec_kit: bool) -> f32 {
        if self.action.eq_ignore_ascii_case("switch") {
            return 0.0;
        }
        let min_t = self.minimum.unwrap_or(0.0);
        match self.skill {
            Some(crate::mission::MsoSkill::Demolitions) => {
                let t = 100.0 / demolitions.max(1.0) + min_t;
                if has_demo_kit { t * 0.5 } else { t }
            }
            Some(crate::mission::MsoSkill::Electronics) => {
                let t = 100.0 / electronics.max(1.0) + min_t;
                if has_elec_kit { t * 0.5 } else { t }
            }
            None => min_t,
        }
    }

    /// The kit this takes (legacy rule kept for recordings before version 72)
    pub fn needs(&self) -> Option<ItemKind> {
        match self.action.to_ascii_lowercase().as_str() {
            "disarm bomb" | "disarm gun" | "place explosives" => Some(ItemKind::DemolitionsKit),
            "plant bug" | "place camera" | "deactivate security" | "download files" | "switch" => Some(ItemKind::ElectronicsKit),
            _ => None,
        }
    }

    /// How long the work takes, in seconds: the object's own `Minimum Time`, or when its `.mso`
    /// is not there, ours by the action. A time of nothing is a moment, not none.
    pub fn seconds(&self) -> f32 {
        if let Some(m) = self.minimum {
            return m.max(0.1);
        }
        match self.action.to_ascii_lowercase().as_str() {
            "disarm bomb" | "disarm gun" => 6.0,
            "place explosives" => 4.0,
            "plant bug" | "place camera" => 3.0,
            "deactivate security" => 4.0,
            "download files" => 5.0,
            _ => 2.0,
        }
    }

    /// What is said when it is done: "DISARMED"...
    pub fn done_text(&self) -> &'static str {
        match self.action.to_ascii_lowercase().as_str() {
            "disarm bomb" | "disarm gun" => "BOMB DISARMED",
            "place explosives" => "EXPLOSIVES PLANTED",
            "plant bug" => "BUG PLANTED",
            "place camera" => "CAMERA PLACED",
            "deactivate security" => "SECURITY DEACTIVATED",
            "download files" => "FILES DOWNLOADED",
            _ => "DONE",
        }
    }
}

/// The objective objects of a difficulty file (`RM13Med.mdf`): after its line "Number of mission
/// objective objects" come, for each, its action, name, model, place, orientation and a flag
pub fn parse_objects(text: &str) -> Vec<MissionObject> {
    let mut lines = text.lines().map(|l| (l, l.split("//").next().unwrap_or("").trim())).peekable();
    while let Some((raw, _)) = lines.next() {
        if !raw.to_ascii_lowercase().contains("number of mission objective objects") {
            continue;
        }
        let n: usize = raw.split("//").next().unwrap_or("").trim().parse().unwrap_or(0);
        let rest: Vec<&str> = lines.map(|(_, l)| l).filter(|l| !l.is_empty()).collect();
        let quoted = |s: &str| s.trim().trim_matches('"').to_string();
        // Each is five lines (its action, name, model, place and orientation), then how many other
        // objects it is linked to (a switch to its mines) and their names
        let mut out = Vec::new();
        let mut at = 0;
        for _ in 0..n {
            let Some([action, name, model, place, orientation, links]) = rest.get(at..at + 6).map(|c| [c[0], c[1], c[2], c[3], c[4], c[5]]) else { break };
            let linked: usize = links.parse().unwrap_or(0);
            at += 6 + linked;
            let v: Vec<f32> = place.split_whitespace().filter_map(|w| w.parse().ok()).collect();
            let [x, y, z] = v[..] else { break };
            let linked = rest.get(at - linked..at).unwrap_or_default().iter().map(|l| quoted(l)).collect();
            let q: Vec<f32> = orientation.split_whitespace().filter_map(|w| w.parse().ok()).collect();
            let turn = match q[..] {
                [x, y, z, w] if (x * x + y * y + z * z + w * w) > 1e-6 => [x, y, z, w],
                _ => [0.0, 0.0, 0.0, 1.0],
            };
            let obj_name = quoted(name);
            let active = !obj_name.contains("~Manipulate");
            out.push(MissionObject { action: quoted(action), name: obj_name, model: quoted(model), pos: [x, y, z], turn, linked, done: false, minimum: None, skill: None, active, done_sound: None, destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None });
        }
        return out;
    }
    Vec::new()
}

/// The objective objects of the difficulty file at `path`; none if it cannot be read
pub fn read_objects(path: &std::path::Path) -> Vec<MissionObject> {
    let mut objects = crate::gamedata::read(path).map(|b| parse_objects(&String::from_utf8_lossy(&b))).unwrap_or_default();
    // Their working times are in the `.mso` files of the game's `actor` folder, found through the
    // layers as any data file is (a mod with only a difficulty file still gets data's)
    for o in &mut objects {
        if let Some(text) = crate::mission::beside(path, "actor", &o.model)
            .and_then(|p| std::fs::read(p).ok())
        {
            if let Ok(file) = crate::mso::read(&text) {
                let silent = ["none", "none.wav"].iter().any(|n| file.sound_destroyed.eq_ignore_ascii_case(n));
                o.mso_type = Some(file.objective);
                let heard = (!file.sound_shot.is_empty() && !file.sound_shot.eq_ignore_ascii_case("none")).then_some(file.sound_shot);
                o.destroyed = Destroyed { effect: file.destroy_action, sound: (!silent && !file.sound_destroyed.is_empty()).then_some(file.sound_destroyed), category: file.destroy_category, hit_sound: heard };
            }
            o.body = Body::read(&text, |file| crate::map::read_model(&crate::mission::beside(path, "model", file)?).ok());
            let text = String::from_utf8_lossy(&text).into_owned();
            o.minimum = crate::mission::mso_seconds(&text);
            o.skill = crate::mission::mso_skill(&text);
            o.done_sound = crate::mission::mso_done_sound(&text);
        }
    }
    objects
}

/// What a timed action is on
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Objective object `n` of `Gadgets::objects`
    Object(usize),
    /// Door `n`'s lock
    Lock(usize),
    /// A charge going down, the face it goes on (pointing out of it), and the model its item file
    /// names
    Place { kind: ChargeKind, pos: V3, facing: V3, normal: V3, door: Option<usize>, record: String, model: Option<String> },
    /// A remote sensor, a jammer or a decoy going down on the floor
    Drop { kind: DropKind, pos: V3, normal: V3, model: Option<String> },
}

/// A timed action under way: the fire button held on a target
#[derive(Clone, Debug, PartialEq)]
pub struct Hold {
    pub target: Target,
    pub elapsed: f32,
    pub duration: f32,
}

impl Target {
    /// Whether two are the same work, so that aiming a little off does not start it over: a charge
    /// is the same on the same door, or within 30 units on a wall
    pub fn same(&self, other: &Target) -> bool {
        match (self, other) {
            (Target::Place { kind: a, pos: p, door: d, .. }, Target::Place { kind: b, pos: q, door: e, .. }) => {
                a == b && d == e && (d.is_some() || (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2) < 900.0)
            }
            _ => self == other,
        }
    }
}

impl Hold {
    /// 0 to 1
    pub fn progress(&self) -> f32 {
        (self.elapsed / self.duration.max(0.01)).clamp(0.0, 1.0)
    }

    /// Time goes by with the button held; true when it is done
    pub fn advance(&mut self, dt: f32) -> bool {
        self.elapsed += dt;
        self.elapsed >= self.duration
    }
}

/// Whether a charge can be put on a face below: its normal's height, or its group's flag for ground however steep
pub fn ground_holds(normal_y: f32, any_slope: bool) -> bool {
    any_slope || normal_y >= GROUND_NORMAL_Y
}

/// A charge or a mine put down
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub kind: ChargeKind,
    pub pos: V3,
    /// Where it faces, on the ground (a claymore's front)
    pub facing: V3,
    /// The face it was put on, pointing out of it: the floor's up, a wall's or the door's face
    pub normal: V3,
    pub door: Option<usize>,
    pub by: usize,
    /// The `ecm.txt` record it goes off as
    pub record: String,
    /// The model its item file names, in `data/model` ("breach_charge.qob", "c4.rob")
    pub model: Option<String>,
    /// On a door it moves with: its place and the tip of its `normal` in the leaf's own space
    pub leaf: Option<(V3, V3)>,
    /// Its number, by which its record knows it (`Item::out`); 0 by the older rules
    pub id: u32,
    /// The game's clock when it was put down
    pub set_at: f32,
}

impl Placed {
    /// Whether a character at `at` sets it off by itself: a claymore's cone, a proximity mine's
    /// ring. A breaching charge or C4 goes only when its owner says.
    pub fn trips(&self, at: V3) -> bool {
        let (dx, dy, dz) = (at[0] - self.pos[0], at[1] - self.pos[1], at[2] - self.pos[2]);
        let flat = (dx * dx + dz * dz).sqrt();
        match self.kind {
            ChargeKind::Proximity => flat <= PROXIMITY_REACH && dy.abs() < 150.0,
            ChargeKind::Claymore => {
                if flat > CLAYMORE_REACH || flat < 1.0 || dy.abs() > 200.0 {
                    return false;
                }
                let f = (self.facing[0] * self.facing[0] + self.facing[2] * self.facing[2]).sqrt().max(1e-6);
                let cos = (dx * self.facing[0] + dz * self.facing[2]) / (flat * f);
                cos >= CLAYMORE_HALF_ANGLE.to_radians().cos()
            }
            ChargeKind::Breaching | ChargeKind::C4 => false,
        }
    }
}

/// What the gadgets did, for the mission rules and the logs to read
#[derive(Clone, Debug, PartialEq)]
pub enum GadgetEvent {
    /// A player finished the work on an objective object: `object` is its name, `action` what
    /// was done ("Disarm Bomb")
    ObjectDone { object: String, action: String, by: usize },
    /// A door's lock was picked
    DoorUnlocked { door: usize, by: usize },
    /// A charge was put down
    Placed { kind: ChargeKind, pos: V3, by: usize },
    /// A charge or mine went off; for a breaching charge, the door it blew open
    Detonated { kind: ChargeKind, pos: V3, door: Option<usize> },
}

/// A remote sensor, a remote jammer or a decoy put down on the floor for the rest of the mission, for the side of
/// the man who put it down
#[derive(Clone, Debug, PartialEq)]
pub struct Puck {
    pub kind: DropKind,
    pub pos: V3,
    /// Which way the surface under it faces
    pub normal: V3,
    /// When it was put down, in the game's seconds
    pub made: f32,
    /// Which way its model's +z points: `device_way`, or under the older rules the surface's normal
    pub way: V3,
    pub by: usize,
    /// The model its item file names; none for one the lab command put down, which is not drawn
    pub model: Option<String>,
    /// The damage it still takes before it is destroyed
    pub points: i32,
    /// Set while it is coming down, what it stood on gone
    pub fall: Option<Fall>,
}

/// A thing coming down: its speed (down is less than nothing) and where the point that comes to rest is
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fall {
    pub speed: f32,
    pub foot: [f32; 3],
    /// Set till the next tick for one that does not step in the tick its fall starts
    pub wait: bool,
}

/// The damage a remote device takes: a number the original fixes
pub const DEVICE_POINTS: i32 = 30;
/// No part of a way larger than this: there is no way
const NO_WAY: f32 = 0.0001;

impl Puck {
    /// A remote sensor on a level floor, with no model
    pub fn sensor(pos: V3, by: usize) -> Puck {
        Puck { kind: DropKind::Sensor, pos, normal: [0.0, 1.0, 0.0], way: [0.0, 0.0, 1.0], made: 0.0, by, model: None, points: DEVICE_POINTS, fall: None }
    }

    /// How its model is turned: from +z to `way`. Straight back it turns about the upright, so it stays upright
    pub fn turn(&self) -> [f32; 4] {
        if 1.0 + self.way[2] < 1e-6 {
            return [0.0, 1.0, 0.0, 0.0];
        }
        turn_from_z(self.way)
    }
}

/// The way a remote device's model points (its +z) when a man looking along `look` puts it on a face with `normal`:
/// his look laid flat in the face, and the world's +z when nothing is left of it
pub fn device_way(look: V3, normal: V3) -> V3 {
    let d = look[0] * normal[0] + look[1] * normal[1] + look[2] * normal[2];
    let flat: V3 = std::array::from_fn(|k| look[k] - normal[k] * d);
    if flat.iter().all(|v| v.abs() <= NO_WAY) {
        return [0.0, 0.0, 1.0];
    }
    unit(flat).unwrap_or([0.0, 0.0, 1.0])
}

/// The turn from +z to the unit way `to`, by the shortest way (x, y, z, w)
pub fn turn_from_z([x, y, z]: [f32; 3]) -> [f32; 4] {
    let w = 1.0 + z;
    // Straight back has no shortest way: any half turn does
    if w < 1e-6 {
        return [1.0, 0.0, 0.0, 0.0];
    }
    let q = [-y, x, 0.0, w];
    let len = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    q.map(|v| v / len)
}

/// Where a charge was put down: which way it faces on the ground, and the face it went on
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seat {
    pub facing: [f32; 3],
    pub normal: [f32; 3],
    /// A breaching charge, flat on a door
    pub on_door: bool,
}

/// The column-major matrix that turns by the unit quaternion `q` (x, y, z, w) and then moves to `pos`
pub fn turned_matrix(pos: [f32; 3], q: [f32; 4]) -> [f32; 16] {
    let n = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    let [x, y, z, w] = if n > 1e-6 { q.map(|v| v / n) } else { [0.0, 0.0, 0.0, 1.0] };
    [
        1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + z * w), 2.0 * (x * z - y * w), 0.0,
        2.0 * (x * y - z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + x * w), 0.0,
        2.0 * (x * z + y * w), 2.0 * (y * z - x * w), 1.0 - 2.0 * (x * x + y * y), 0.0,
        pos[0], pos[1], pos[2], 1.0,
    ]
}

/// The column-major matrix a charge's model is drawn by, and struck by: from its own space to its place
pub fn seat_matrix(pos: [f32; 3], seat: &Seat, lo: [f32; 3], hi: [f32; 3]) -> [f32; 16] {
    let world_up = [0.0, 1.0, 0.0];
    let (x, y, z) = if seat.on_door {
        let z = unit([seat.normal[0], 0.0, seat.normal[2]]).unwrap_or([0.0, 0.0, 1.0]);
        let x = unit(cross(world_up, z)).unwrap_or([1.0, 0.0, 0.0]);
        (x, cross(z, x), z)
    } else {
        let y = unit(seat.normal).unwrap_or(world_up);
        // The front along the face: the way it was put down, or, on a wall, straight up the wall
        let f = seat.facing;
        let along = |v: [f32; 3]| { let d = v[0] * y[0] + v[1] * y[1] + v[2] * y[2]; [v[0] - d * y[0], v[1] - d * y[1], v[2] - d * y[2]] };
        let z = unit(along(f)).or_else(|| unit(along(world_up))).unwrap_or([0.0, 0.0, 1.0]);
        (cross(y, z), y, z)
    };
    let outside = (0..3).any(|a| lo[a] > 0.0 || hi[a] < 0.0);
    let anchor = if outside { [(lo[0] + hi[0]) / 2.0, lo[1], (lo[2] + hi[2]) / 2.0] } else { [0.0; 3] };
    let t: [f32; 3] = std::array::from_fn(|i| pos[i] - (x[i] * anchor[0] + y[i] * anchor[1] + z[i] * anchor[2]));
    [x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, t[0], t[1], t[2], 1.0]
}

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (l > 1e-4).then(|| v.map(|x| x / l))
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// What a man's fire button has done with his charges
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Trigger {
    /// He has set or fired one and not yet let go
    pub used: bool,
    /// The mission clock at his last C4 or claymore fire
    pub fired_at: Option<f32>,
}

/// Everything the gadgets keep in a game
#[derive(Clone, Debug, Default)]
pub struct Gadgets {
    /// Each player's, by slot
    pub loadouts: Vec<Loadout>,
    /// The mission's objective objects
    pub objects: Vec<MissionObject>,
    /// The timed action each player has under way
    pub holds: Vec<Option<Hold>>,
    pub placed: Vec<Placed>,
    /// The remote heartbeat sensors put down
    pub pucks: Vec<Puck>,
    /// The rooms (by number) the mission's room flags hide from a heartbeat sensor
    pub quiet_rooms: Vec<u32>,
    /// Doors locked, jammed (never open, take no damage) and doors blown open
    pub locked: Vec<usize>,
    pub jammed: Vec<usize>,
    pub blown: Vec<usize>,
    /// What happened, until the reader takes it (`take_events`)
    pub events: Vec<GadgetEvent>,
    /// The last timed action to run to its end (not cancelled), for the action bar's moment of
    /// completion: the slot, the action and when. Not in the checksum.
    pub bar_done: Option<(usize, crate::action_bar::ActionId, f32)>,
    /// Each man's fire button, by slot
    pub triggers: Vec<Trigger>,
    /// The number of the last device put down
    pub devices: u32,
}

impl Gadgets {
    pub fn loadout(&mut self, slot: usize) -> &mut Loadout {
        if self.loadouts.len() <= slot {
            self.loadouts.resize_with(slot + 1, Loadout::default);
        }
        &mut self.loadouts[slot]
    }

    pub fn loadout_of(&self, slot: usize) -> Option<&Loadout> {
        self.loadouts.get(slot)
    }

    pub fn trigger(&mut self, slot: usize) -> &mut Trigger {
        if self.triggers.len() <= slot {
            self.triggers.resize(slot + 1, Trigger::default());
        }
        &mut self.triggers[slot]
    }

    /// The timed action of `slot`, for the progress bar
    /// The night vision key of the man in `slot`
    pub fn night_key(&mut self, slot: usize) {
        // Nothing while he works on an object or a door
        if matches!(self.hold_of(slot), Some(Hold { target: Target::Object(_) | Target::Lock(_), .. })) {
            return;
        }
        self.loadout(slot).toggle_night();
    }

    pub fn hold_of(&self, slot: usize) -> Option<&Hold> {
        self.holds.get(slot)?.as_ref()
    }

    pub fn set_hold(&mut self, slot: usize, hold: Option<Hold>) {
        if self.holds.len() <= slot {
            self.holds.resize(slot + 1, None);
        }
        self.holds[slot] = hold;
    }

    /// The events so far, which are then forgotten
    pub fn take_events(&mut self) -> Vec<GadgetEvent> {
        std::mem::take(&mut self.events)
    }

    /// Whether item `slot` holds anything that stops the gun: a gadget in hand
    pub fn in_hand(&self, slot: usize) -> bool {
        self.loadout_of(slot).is_some_and(|l| l.selected.is_some())
    }

    pub fn night(&self, slot: usize) -> bool {
        self.loadout_of(slot).is_some_and(|l| l.night)
    }

    /// Whether every object with this name has been destroyed, so that the name finds nothing
    pub fn all_gone(&self, name: &str) -> bool {
        let mut named = self.objects.iter().filter(|o| o.name.eq_ignore_ascii_case(name)).peekable();
        named.peek().is_some() && named.all(|o| o.wear.gone)
    }

    /// Whether there are objects with this name and none of them can be worked
    pub fn nothing_to_work(&self, name: &str) -> bool {
        let mut named = self.objects.iter().filter(|o| o.name.eq_ignore_ascii_case(name)).peekable();
        named.peek().is_some() && !named.any(|o| o.workable())
    }

    /// Whether every object with this name is done (for an objective that names it)
    pub fn object_done(&self, name: &str) -> bool {
        let mut any = false;
        for o in self.objects.iter().filter(|o| o.name.eq_ignore_ascii_case(name)) {
            any = true;
            if !o.done {
                return false;
            }
        }
        any
    }
}

/// What the screen shows of a player's gadgets, for the overlay
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GadgetView {
    pub night: bool,
    /// How far night vision's fade has got, 0 to 1 (see `flash::Sight`): the player's view
    /// sets it, the gadgets do not know
    pub night_fade: f32,
    /// How much the view is magnified (1 for none)
    pub magnification: f32,
    /// The magnification is the binoculars' rather than a scope's
    pub binoculars: bool,
    /// The heartbeat sensor's blips, when it is out
    pub sensor: Option<Vec<Blip>>,
    /// The reticle the item in hand names (its file's reticle type), none with the gun out
    pub reticle: Option<String>,
    /// With the binoculars in hand: centimetres from the eye to the level, object or person the view's
    /// middle rests on, none when nothing is within the range finder's reach
    pub range: Option<f32>,
}

/// Gadget kits the console's `kit` hands out, to try them without a plan
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KitPreset {
    Sensor,
    Demo,
    Elec,
    Lock,
    Breach,
    C4,
    Claymore,
    Mine,
    /// The devices put down on the floor: a remote sensor, a remote jammer, a decoy
    Remote,
    Jammer,
    Decoy,
    Binoc,
    /// One of each of the above
    All,
}

impl KitPreset {
    pub const ALL: [KitPreset; 13] = [KitPreset::Sensor, KitPreset::Demo, KitPreset::Elec, KitPreset::Lock, KitPreset::Breach, KitPreset::C4, KitPreset::Claymore, KitPreset::Mine, KitPreset::Remote, KitPreset::Jammer, KitPreset::Decoy, KitPreset::Binoc, KitPreset::All];

    pub fn name(self) -> &'static str {
        match self {
            KitPreset::Sensor => "sensor", KitPreset::Demo => "demo", KitPreset::Elec => "elec", KitPreset::Lock => "lock", KitPreset::Breach => "breach",
            KitPreset::C4 => "c4", KitPreset::Claymore => "claymore", KitPreset::Mine => "mine", KitPreset::Remote => "remote", KitPreset::Jammer => "jammer", KitPreset::Decoy => "decoy", KitPreset::Binoc => "binoc", KitPreset::All => "all",
        }
    }

    pub fn from_name(name: &str) -> Option<KitPreset> {
        KitPreset::ALL.into_iter().find(|p| p.name().eq_ignore_ascii_case(name))
    }

    /// The equipment files, as a plan lists them, each with its count
    pub fn kit(self) -> Vec<(String, u32)> {
        let one = |f: &str, n: u32| (f.to_string(), n);
        match self {
            KitPreset::Sensor => vec![one("ex_hbsensor.eq", 1)],
            KitPreset::Demo => vec![one("ex_demokit.eq", 1)],
            KitPreset::Elec => vec![one("ex_eleckit.eq", 1)],
            KitPreset::Lock => vec![one("ex_lockkit.eq", 1)],
            KitPreset::Breach => vec![one("ex_breach.eq", 2)],
            KitPreset::C4 => vec![one("ex_c4.eq", 2)],
            KitPreset::Claymore => vec![one("ex_claymore.eq", 2)],
            KitPreset::Mine => vec![one("ex_proximitymine.eq", 2)],
            KitPreset::Remote => vec![one("ex_sahbsensor.eq", 2)],
            KitPreset::Jammer => vec![one("ex_sahbsensorjammer.eq", 2)],
            KitPreset::Decoy => vec![one("ex_falsehbpuck.eq", 2)],
            KitPreset::Binoc => vec![one("ex_binoculars.eq", 1)],
            KitPreset::All => ["ex_hbsensor.eq", "ex_demokit.eq", "ex_eleckit.eq", "ex_lockkit.eq", "ex_binoculars.eq"].iter().map(|f| one(f, 1))
                .chain([one("ex_breach.eq", 2), one("ex_c4.eq", 2), one("ex_claymore.eq", 2), one("ex_proximitymine.eq", 2), one("ex_sahbsensor.eq", 2), one("ex_sahbsensorjammer.eq", 2), one("ex_falsehbpuck.eq", 2)]).collect(),
        }
    }
}

/// How long the green takes to come up when night vision goes on, and the normal picture to come up
/// from black when it goes off, in seconds
/// (the original's setting, 1.0)
pub const NIGHT_FADE_SECONDS: f32 = 1.0;

/// The night-vision picture's colour filter at `progress` of the fade (1 when it is all the way
/// on): the frame is multiplied by it, so only the green channel is left, and the green is
/// let through as far as the fade has got (the original pushes a (0, g, 0, 1) colour, g the fade's
/// progress, and its retail pictures have no red or blue anywhere in the 3D view). What the fade
/// does to the sky is not known.
pub const fn night_tint(progress: f32) -> [f32; 3] {
    [0.0, progress, 0.0]
}

/// What a pixel of the 3D view becomes in night vision, all the way on: the lit colour's green
/// channel alone
pub fn night_pixel(rgb: [f32; 3]) -> [f32; 3] {
    let t = night_tint(1.0);
    [rgb[0] * t[0], rgb[1] * t[1], rgb[2] * t[2]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::equipment::parse_item;

    #[test]
    fn the_night_vision_key_does_nothing_while_he_works_on_an_object_or_a_door() {
        let mut g = Gadgets::default();
        for target in [Target::Object(0), Target::Lock(0)] {
            g.set_hold(0, Some(Hold { target, elapsed: 0.0, duration: 5.0 }));
            g.night_key(0);
            assert!(!g.night(0));
        }
        g.set_hold(0, None);
        g.night_key(0);
        assert!(g.night(0));
    }

    fn item(text: &str) -> Rc<ItemDef> {
        Rc::new(parse_item(text).unwrap())
    }

    const HB: &str = "ST_EQP_HBSENSOR\n\"HeartbeatSensor\"\nSpecial\n20\n\"a.rsb\"\n\"b.rsb\"\n\"original cross\"\n";
    const DEMO: &str = "ST_EQP_DEMOLITIONS_KIT\n\"Demolitions Kit\"\nSpecial\n30\n\"a.rsb\"\n\"b.rsb\"\n\"none\"\n";
    const BINOC: &str = "ST_EQP_BINOCULARS\n\"Binoculars\"\nBinocular\n20\n\"a.rsb\"\n\"b.rsb\"\n\"binocular\"\n2\n4.0\n8.0\n";
    const BREACH: &str = "ST_EQP_BREACHING_CHARGE\n\"BreachingCharge\"\n\"Remote Charge\"\n30\n\"a.rsb\"\n\"b.rsb\"\n\"c.rsb\"\n\"grenade\"\n\"breach_charge.qob\"\n\"Breaching Charge\"";

    fn kit() -> Loadout {
        Loadout::new(&[(item(HB), 1), (item(DEMO), 1), (item(BINOC), 1), (item(BREACH), 2)])
    }

    #[test]
    fn the_item_key_steps_through_the_items_and_back_to_the_gun() {
        let mut l = kit();
        assert!(l.in_hand().is_none());
        let mut seen = Vec::new();
        while l.select_next() {
            seen.push(l.in_hand().unwrap().def.name.clone());
        }
        assert_eq!(seen, ["HeartbeatSensor", "Demolitions Kit", "Binoculars", "BreachingCharge"]);
        assert!(l.selected.is_none(), "after the last, the gun is out");
        assert!(l.select_next(), "and the key starts again");
    }

    #[test]
    fn an_item_used_up_is_skipped() {
        let mut l = Loadout::new(&[(item(BREACH), 1), (item(HB), 1)]);
        l.select_next();
        l.spend();
        assert_eq!(l.in_hand().unwrap().left, 0);
        l.put_away();
        assert!(l.select_next());
        assert_eq!(l.kind(), Some(ItemKind::HeartbeatSensor), "the spent charge is not offered");
    }

    #[test]
    fn select_kind_takes_out_the_first_of_a_kind() {
        let mut l = kit();
        assert!(l.select_kind(ItemKind::DemolitionsKit));
        assert_eq!(l.selected, Some(1));
        assert!(!l.select_kind(ItemKind::LockpickKit) && l.selected.is_none());
        assert_eq!(l.count(ItemKind::Charge(ChargeKind::Breaching)), 2);
    }

    #[test]
    fn with_hold_to_zoom_letting_go_drops_the_scope() {
        let mut l = Loadout::default();
        let scope = [3.0, 12.0];
        l.cycle_zoom(&scope);
        assert_eq!(l.target_magnification(&scope), 3.0);
        l.step_zoom(1.0);
        assert_eq!(l.magnification(&scope), 3.0);
        l.release_zoom();
        assert_eq!(l.target_magnification(&scope), 1.0, "letting go targets none");
        l.step_zoom(1.0);
        assert_eq!(l.magnification(&scope), 1.0, "letting go finishes at none");
        let mut b = kit();
        b.select_kind(ItemKind::Binoculars);
        b.release_zoom();
        assert_eq!(b.magnification(&[6.0]), 4.0, "the binoculars keep their zoom");
    }

    #[test]
    fn a_scope_cycles_up_and_back_down_and_reverses_mid_close() {
        let mut l = Loadout::default();
        let scope = [3.0, 12.0];
        assert_eq!(l.magnification(&scope), 1.0);
        // AWS ping-pong: 1 -> 3 -> 12 -> 3 -> 1 -> 3
        for want in [3.0, 12.0, 3.0, 1.0, 3.0] {
            l.cycle_zoom(&scope);
            assert_eq!(l.target_magnification(&scope), want);
            l.step_zoom(1.0);
            assert_eq!(l.magnification(&scope), want);
        }
        // Pressing again while still closing in reverses the step
        l.cycle_zoom(&scope);
        assert_eq!(l.target_magnification(&scope), 12.0);
        assert!(l.zoom_closing());
        l.step_zoom(0.02);
        assert!(l.zoom_closing());
        l.cycle_zoom(&scope);
        assert_eq!(l.target_magnification(&scope), 3.0, "reversed mid-close back to 3");
        // Transition time is |new - old| * 0.25 s (~0.35 s for PSG1 1 -> 6, ~0.07 s for M4 1 -> 1.25)
        let psg_dur = zoom_transition_seconds(view_angle(1.0), view_angle(6.0));
        let m4_dur = zoom_transition_seconds(view_angle(1.0), view_angle(1.25));
        assert!((psg_dur - 0.35).abs() < 0.02, "psg_dur={psg_dur}");
        assert!((m4_dur - 0.07).abs() < 0.02, "m4_dur={m4_dur}");
        // AI target zoom: last entry <= 10.0, stopping at first > 10.0
        assert_eq!(ai_want_zoom(&[6.0], true), 6.0);
        assert_eq!(ai_want_zoom(&[3.0, 12.0], true), 3.0);
        assert_eq!(ai_want_zoom(&[1.25], true), 1.25);
        assert_eq!(ai_want_zoom(&[6.0], false), 1.0);
        l.cycle_zoom(&[]);
        assert_eq!(l.zoom, 0, "no scope, no zoom");
    }

    #[test]
    fn binoculars_start_zoomed_step_through_their_zooms_and_never_go_off_until_put_away() {
        let mut l = kit();
        l.select_kind(ItemKind::Binoculars);
        assert_eq!(l.magnification(&[6.0]), 4.0, "the gun's scope is not used");
        l.cycle_zoom(&[6.0]);
        l.step_zoom(1.0);
        assert_eq!(l.magnification(&[6.0]), 8.0);
        l.cycle_zoom(&[6.0]);
        l.step_zoom(1.0);
        assert_eq!(l.magnification(&[6.0]), 4.0);
        l.put_away();
        assert_eq!(l.magnification(&[6.0]), 1.0);
    }

    #[test]
    fn zoom_in_and_out_stop_at_the_ends_of_a_guns_list() {
        let mut l = Loadout::default();
        let scope = [1.6, 6.0];
        l.zoom_in(&scope);
        l.step_zoom(1.0);
        assert_eq!(l.magnification(&scope), 1.6);
        l.zoom_in(&scope);
        l.step_zoom(1.0);
        assert_eq!(l.magnification(&scope), 6.0);
        l.zoom_in(&scope);
        l.step_zoom(1.0);
        assert_eq!(l.magnification(&scope), 6.0, "stops at the top, no wrap");
        assert!(!l.zoom_moving(), "nothing to move to");
        for want in [1.6, 1.0, 1.0] {
            l.zoom_out(&scope);
            l.step_zoom(1.0);
            assert_eq!(l.magnification(&scope), want);
        }
        l.zoom_in(&[]);
        assert_eq!(l.zoom, 0, "a gun with no zoom stays at 1");
    }

    #[test]
    fn zoom_in_and_out_move_the_view_at_the_original_speed() {
        let mut l = Loadout::default();
        l.zoom_in(&[6.0]);
        assert!(l.zoom_moving() && l.zoom_closing());
        let want = zoom_transition_seconds(view_angle(1.0), view_angle(6.0));
        l.step_zoom(want - 0.01);
        assert!(l.zoom_moving());
        l.step_zoom(0.02);
        assert!(!l.zoom_moving());
    }

    #[test]
    fn zoom_in_and_out_use_the_binoculars_own_list_and_stop_at_its_ends() {
        let mut l = kit();
        l.select_kind(ItemKind::Binoculars);
        assert_eq!(l.magnification(&[6.0]), 4.0);
        l.zoom_out(&[6.0]);
        l.step_zoom(1.0);
        assert_eq!(l.magnification(&[6.0]), 4.0, "already at the first");
        l.zoom_in(&[6.0]);
        l.step_zoom(1.0);
        assert_eq!(l.magnification(&[6.0]), 8.0);
        l.zoom_in(&[6.0]);
        l.step_zoom(1.0);
        assert_eq!(l.magnification(&[6.0]), 8.0, "already at the last");
        l.zoom_out(&[6.0]);
        l.step_zoom(1.0);
        assert_eq!(l.magnification(&[6.0]), 4.0);
    }

    #[test]
    fn a_kit_in_hand_has_no_zoom() {
        let mut l = kit();
        l.select_kind(ItemKind::DemolitionsKit);
        l.cycle_zoom(&[6.0]);
        assert_eq!(l.magnification(&[6.0]), 1.0);
    }

    #[test]
    fn night_picture_keeps_only_green() {
        assert_eq!(night_pixel([0.9, 0.4, 0.7]), [0.0, 0.4, 0.0]);
        assert_eq!(night_pixel([0.0, 0.0, 0.0]), [0.0, 0.0, 0.0]);
        assert_eq!(night_tint(1.0), [0.0, 1.0, 0.0]);
    }

    #[test]
    fn night_vision_toggles() {
        let mut l = Loadout::default();
        assert!(!l.night);
        l.toggle_night();
        assert!(l.night);
        l.toggle_night();
        assert!(!l.night);
    }

    #[test]
    fn zooming_narrows_the_field_by_the_tangent() {
        assert_eq!(zoomed_fov(90.0, 1.0), 90.0);
        let z = zoomed_fov(90.0, 6.0);
        assert!((z - 2.0 * (1.0f32 / 6.0).atan().to_degrees()).abs() < 1e-3 && z < 20.0, "{z}");
        assert!(zoomed_fov(90.0, 12.0) < zoomed_fov(90.0, 6.0));
    }

    #[test]
    fn the_sensor_shows_heartbeats_within_its_range_nearest_first_in_the_carriers_frame() {
        // Facing +z (map): ahead is +z, right is +x
        let (f, r) = ([0.0, 1.0], [1.0, 0.0]);
        let targets = [([300.0, 0.0, 400.0], true), ([0.0, 0.0, 1900.0], false), ([0.0, 0.0, 2100.0], true), ([-100.0, 0.0, -100.0], true)];
        let got = blips([0.0; 3], f, r, &targets, SENSOR_RANGE);
        assert_eq!(got.len(), 3, "the one at 21 m is out of range: {got:?}");
        assert!(got.windows(2).all(|w| w[0].dist <= w[1].dist));
        assert_eq!((got[0].right, got[0].ahead, got[0].hostile), (-100.0, -100.0, true), "behind and to the left");
        assert_eq!((got[1].right, got[1].ahead, got[1].dist, got[1].hostile), (300.0, 400.0, 500.0, true));
        assert!(!got[2].hostile, "a hostage");
        assert!(blips([0.0; 3], f, r, &targets, 100.0).is_empty());
    }

    const MDF: &str = "x\n// stuff\n12\t// Number of mission objective objects\n\"Disarm Bomb\"\n\"bomb\"\n\"tm01_suit_bomb_open.mso\"\n100 200 300\n0 0 0 1\n0\n\n\"Plant Bug\"\n\"phone\"\n\"phone.mso\"\n-5.5 6 7\n0 0 0 1\n0\n\n\"Switch\"\n\"Switch\"\n\"s.mso\"\n1 2 3\n0 0 0 1\n0\n";

    #[test]
    fn a_difficulty_file_lists_its_objective_objects() {
        let text = MDF.replace("12\t//", "3\t//");
        let o = parse_objects(&text);
        assert_eq!(o.len(), 3);
        assert_eq!((o[0].action.as_str(), o[0].name.as_str(), o[0].model.as_str(), o[0].pos), ("Disarm Bomb", "bomb", "tm01_suit_bomb_open.mso", [100.0, 200.0, 300.0]));
        assert_eq!(o[1].pos, [-5.5, 6.0, 7.0]);
        assert_eq!(o[0].needs(), Some(ItemKind::DemolitionsKit));
        assert_eq!(o[1].needs(), Some(ItemKind::ElectronicsKit));
        assert!(parse_objects("0\t// Number of mission objective objects\n").is_empty());
        assert!(parse_objects("no objects here").is_empty());
    }

    #[test]
    fn a_switch_names_the_objects_it_is_linked_to() {
        let text = "3 // Number of mission objective objects\n\"Disarm Bomb\"\n\"Mine1\"\n\"landmine.mso\"\n1 2 3\n0 0 0 1\n0\n\"Switch\"\n\"Switch4\"\n\"mineswitch.mso\"\n4 5 6\n0 0.7 0 -0.7\n2\n\"Mine5\"\n\"Mine6\"\n\"Plant Bug\"\n\"Phone\"\n\"p.mso\"\n7 8 9\n0 0 0 1\n0\n";
        let o = parse_objects(text);
        assert_eq!(o.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["Mine1", "Switch4", "Phone"]);
        assert_eq!(o[1].linked, ["Mine5", "Mine6"]);
        assert_eq!(o[2].pos, [7.0, 8.0, 9.0], "the record after a linked one is read from the right line");
    }

    #[test]
    fn an_objects_work_takes_the_minimum_time_of_its_mso() {
        let mut o = parse_objects(&MDF.replace("12\t//", "1\t//")).remove(0);
        assert_eq!(o.seconds(), 6.0, "ours, with no file");
        o.minimum = Some(8.0);
        assert_eq!(o.seconds(), 8.0);
        o.minimum = Some(0.0);
        assert!(o.seconds() > 0.0 && o.seconds() < 0.5, "no time is a moment");
        // The game's own: CL15's capsule says 6, its computer 4, its alarm switch nothing
        let cl15 = std::path::Path::new("data/mission/CL15_ASLMED.mdf");
        if !cl15.exists() {
            return;
        }
        let objects = read_objects(cl15);
        let by = |name: &str| objects.iter().find(|o| o.name == name).unwrap();
        assert_eq!(by("BombB").seconds(), 6.0);
        assert_eq!(by("Computer").seconds(), 4.0);
        assert_eq!(by("Alarm1").minimum, Some(0.0));
        // Not the table's 6 s for every bomb: CL10's drum bomb takes 8, and its switch is linked to it
        let cl10 = read_objects(std::path::Path::new("data/mission/CL10_HRCMED.mdf"));
        assert_eq!(cl10.iter().find(|o| o.name == "bomb").map(|o| o.minimum), Some(Some(8.0)));
        assert_eq!(cl10.iter().find(|o| o.name == "bomb").and_then(|o| o.mso_type.as_deref()), Some("Disarm Bomb"), "the kind its .mso names, which an ACTIONS order asks for");
        assert_eq!(cl10.iter().find(|o| o.name == "switch").unwrap().linked, ["bomb"]);
    }

    #[test]
    fn the_data_missions_objects_read() {
        let dir = std::path::Path::new("data/mission");
        let Ok(text) = std::fs::read(dir.join("RM13Med.mdf")) else { return };
        let o = parse_objects(&String::from_utf8_lossy(&text));
        assert!(!o.is_empty());
        assert!(o.iter().any(|o| o.name == "ElectricalPanel" && o.action == "Place Explosives"), "{o:?}");
        assert!(o.iter().any(|o| o.action == "Disarm Bomb" && o.model == "landmine.mso"));
        assert_eq!(o.len(), 12, "every object of the file reads, the linked names too");
        let switch = o.iter().find(|o| o.name == "Switch4").unwrap();
        assert_eq!(switch.linked, ["Mine7", "Mine8"]);
        assert!(o.iter().all(|o| o.pos[0] > 1000.0), "{o:?}");
    }

    #[test]
    fn a_timed_action_finishes_after_its_time() {
        let mut h = Hold { target: Target::Object(0), elapsed: 0.0, duration: 6.0 };
        assert!(!h.advance(2.0));
        assert!((h.progress() - 1.0 / 3.0).abs() < 1e-6);
        assert!(!h.advance(3.9));
        assert!(h.advance(0.2));
        assert_eq!(h.progress(), 1.0);
    }

    #[test]
    fn a_claymore_trips_in_its_cone_and_a_mine_in_its_ring() {
        let clay = Placed { kind: ChargeKind::Claymore, pos: [0.0, 0.0, 0.0], facing: [0.0, 0.0, 1.0], normal: [0.0, 1.0, 0.0], door: None, by: 0, record: "claymore".to_string(), model: None, leaf: None, id: 0, set_at: 0.0 };
        assert!(clay.trips([0.0, 0.0, 300.0]));
        assert!(clay.trips([250.0, 0.0, 300.0]), "within 60 degrees");
        assert!(!clay.trips([0.0, 0.0, -300.0]), "behind it");
        assert!(!clay.trips([0.0, 0.0, 600.0]), "out of reach");
        let mine = Placed { kind: ChargeKind::Proximity, ..clay.clone() };
        assert!(mine.trips([0.0, 0.0, -200.0]) && !mine.trips([0.0, 0.0, 300.0]));
        let c4 = Placed { kind: ChargeKind::C4, ..clay };
        assert!(!c4.trips([0.0, 0.0, 10.0]), "C4 waits for its owner");
    }

    #[test]
    fn every_kit_preset_names_files_that_read_as_gadgets() {
        let dir = std::path::Path::new("data/kit");
        for p in KitPreset::ALL {
            assert_eq!(KitPreset::from_name(p.name()), Some(p));
            if dir.join("ex_c4.eq").exists() {
                let got = crate::equipment::read_items(dir, &p.kit());
                assert_eq!(got.len(), p.kit().len(), "{}: every file is a gadget", p.name());
            }
        }
        assert_eq!(KitPreset::from_name("nothing"), None);
    }

    #[test]
    fn a_named_object_is_done_when_all_of_that_name_are() {
        let mut g = Gadgets { objects: parse_objects(&MDF.replace("12\t//", "3\t//")), ..Gadgets::default() };
        assert!(!g.object_done("bomb") && !g.object_done("nothing"));
        g.objects[0].done = true;
        assert!(g.object_done("BOMB"));
    }

    // CL08's second jet: its record's orientation line is a quaternion (x, y, z, w), half a turn
    // about the up axis; it is kept, and a record whose line does not read is unturned
    #[test]
    fn an_objects_turn_is_read_from_its_record() {
        let text = "2 // Number of mission objective objects\n\"[None]\"\n\"Hawker 2\"\n\"hawker.mso\"\n43301.1 32767 41357.2\n0 0.999978 0 0.00654486\n0\n\"[None]\"\n\"x\"\n\"x.mso\"\n1 2 3\nturned\n0\n";
        let objects = parse_objects(text);
        assert_eq!(objects.len(), 2);
        assert_eq!(objects[0].turn, [0.0, 0.999978, 0.0, 0.00654486]);
        assert_eq!(objects[1].turn, [0.0, 0.0, 0.0, 1.0]);
    }
}
