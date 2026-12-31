//! The PLAN page's 3D view: whether it is up, its level read on a thread of its own, how far it
//! has tilted in, and what a place of the screen means on it. Flat and 3D are one view that tilts
//! (`plan_view::View`), so place, zoom, turn and choice are the same in both.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

use super::plan_gl::{Floor, Holes, Model, PlanGl};
use super::plan_mesh::{self, Area, Mesh, CUT, V3};
use super::plan_page::{PlanPage, TEAM_NAMES};
use super::plan_view::{LookCam, View, KEEP};
use super::plan_walk::Walk;
use crate::shell::plan_map::{self, PlanMap, Scene};

/// The tilt the view starts at, radians off straight down (the game map's own 15 degrees shows
/// almost no walls)
const TILT_FIRST: f32 = 36.0 * std::f32::consts::PI / 180.0;
/// How long the view takes to tilt in or back, and to go to another floor (the game map's glide)
const TILT_SECONDS: f32 = 0.35;
/// The height of a man's eyes over his floor, as the game has them
pub const EYE: f32 = crate::collision::STAND_EYE;
/// LOOK's camera: how much it sees from top to bottom, first, least and most, radians
const LOOK_FOV: f32 = 58.0 * std::f32::consts::PI / 180.0;
const LOOK_FOV_LEAST: f32 = 25.0 * std::f32::consts::PI / 180.0;
const LOOK_FOV_MOST: f32 = 75.0 * std::f32::consts::PI / 180.0;
/// The most LOOK is turned up or down, radians
const LOOK_UP_MOST: f32 = 1.2;

/// The last tilt, kept while the launcher runs (the bits of an f32; 0: none yet)
static TILT: AtomicU32 = AtomicU32::new(0);

pub fn kept_tilt() -> f32 {
    match TILT.load(Ordering::Relaxed) {
        0 => TILT_FIRST,
        bits => f32::from_bits(bits),
    }
}

/// The level as the view has it
pub struct Built {
    pub model: Arc<Model>,
    /// One for each of the planning map's floors, in its order
    pub floors: Vec<Arc<Floor>>,
    /// The building's area, (x, z, x, z)
    pub house: [f32; 4],
    /// The largest roofed part of it alone, which the first view is fitted to
    pub main: [f32; 4],
}

enum Load {
    Not,
    Loading(Receiver<Option<Built>>),
    Ready(Arc<Built>),
    Failed,
}

/// Looking from a point
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// The point, by its place among the chosen team's, and that team
    pub team: usize,
    pub k: usize,
    pub yaw: f32,
    /// Up of level, radians
    pub rise: f32,
    pub fov: f32,
}

/// The view's state on the page
pub struct Solid {
    /// The 3D view is asked for
    pub want: bool,
    /// How far it has tilted in: 0 the flat map, 1 the 3D view
    pub t: f32,
    /// Radians off straight down, when tilted right in
    pub tilt: f32,
    pub look: Option<Look>,
    pub walk: Option<Walk>,
    /// The height of floor the camera looks at, gliding to the shown floor's
    ground: Option<f32>,
    load: Load,
    pub gl: Arc<PlanGl>,
    /// Every team's route is shown, not only the chosen one's
    pub all_routes: bool,
    /// The view menu changed it: the launcher keeps it
    pub routes_changed: bool,
    /// The player has set the zoom himself: switching views leaves it
    own_zoom: bool,
    /// The 3D view is to be fitted once its level is read
    fit_wanted: bool,
    fit: Option<Fit>,
}

/// The zoom and middle of the flat map and of the fitted 3D view, between which the tilt goes
#[derive(Clone, Copy)]
struct Fit {
    flat: (f32, [f32; 2]),
    solid: (f32, [f32; 2]),
}

impl Default for Solid {
    fn default() -> Solid {
        Solid { want: false, t: 0.0, tilt: kept_tilt(), look: None, walk: None, ground: None, load: Load::Not, gl: Default::default(), all_routes: false, routes_changed: false, own_zoom: false, fit_wanted: false, fit: None }
    }
}

impl Solid {
    pub fn built(&self) -> Option<&Arc<Built>> {
        match &self.load {
            Load::Ready(b) => Some(b),
            _ => None,
        }
    }

    pub fn loading(&self) -> bool {
        self.want && matches!(self.load, Load::Loading(_))
    }

    /// Whether the view cannot be drawn here
    pub fn cannot(&self) -> bool {
        matches!(self.load, Load::Failed) || self.gl.failed()
    }

    pub fn set_tilt(&mut self, to: f32) {
        self.tilt = to.clamp(plan_map::PITCH_MIN, plan_map::PITCH_MAX);
        TILT.store(self.tilt.to_bits(), Ordering::Relaxed);
    }

    /// A level already read (tests)
    #[cfg(test)]
    pub(crate) fn with_built(built: Built) -> Solid {
        Solid { load: Load::Ready(Arc::new(built)), ..Solid::default() }
    }
}

/// The floors' walkable triangles and heights, and the area they cover
fn floors_of(scene: &Scene) -> (Vec<(f32, Vec<[V3; 3]>)>, Option<Area>) {
    let held = |f: &crate::map_view::FloorPlan| f.tris.iter().filter(|t| !f.beyond.contains(t)).copied().collect::<Vec<_>>();
    let floors: Vec<(f32, Vec<[V3; 3]>)> = scene.levels.iter().map(|l| {
        let walk = l.rooms.iter().flat_map(|&r| scene.rooms[r].floors.iter()).filter(|f| (f.level - l.key).abs() < 0.01).flat_map(held).collect();
        (l.height, walk)
    }).collect();
    let area = Area::of(floors.iter().flat_map(|f| f.1.iter()));
    (floors, area)
}

/// The largest of the separate areas some triangles cover, those whose boxes touch being one
fn largest_part(tris: &[&[V3; 3]]) -> Option<Area> {
    let mut parts: Vec<Area> = Vec::new();
    for t in tris {
        let Some(mut a) = Area::of(std::iter::once(*t)) else { continue };
        // Grown by what it touches, it may touch more
        while let Some(k) = parts.iter().position(|b| (0..2).all(|i| a.lo[i] <= b.hi[i] && b.lo[i] <= a.hi[i])) {
            let b = parts.swap_remove(k);
            a = Area { lo: [0, 1].map(|i| a.lo[i].min(b.lo[i])), hi: [0, 1].map(|i| a.hi[i].max(b.hi[i])) };
        }
        parts.push(a);
    }
    let size = |a: &Area| (a.hi[0] - a.lo[0]) * (a.hi[1] - a.lo[1]);
    parts.into_iter().max_by(|a, b| size(a).total_cmp(&size(b)))
}

/// The level of a mesh and its floors, worked for the view
pub(crate) fn build(mesh: Mesh, holes: std::collections::HashMap<u32, Holes>, floors: Vec<(f32, Vec<[V3; 3]>)>, all: Area) -> Built {
    // The building: the floor that has something of the level over it (streets and gardens have the sky)
    let roofed = floors.iter().flat_map(|f| f.1.iter()).filter(|t| {
        let mid = [0, 1, 2].map(|i| (t[0][i] + t[1][i] + t[2][i]) / 3.0);
        mesh.first_hit([mid[0], mid[1] + 5.0, mid[2]], [0.0, 1.0, 0.0], plan_map::FAR, |k, _| !mesh.faces[k].plant).is_some()
    });
    let roofed: Vec<&[V3; 3]> = roofed.collect();
    let house = Area::of(roofed.iter().copied()).unwrap_or(all);
    let main = largest_part(&roofed).unwrap_or(house);
    let floors = floors.into_iter().map(|(height, walk)| {
        Arc::new(Floor { height, tops: plan_mesh::wall_tops(&mesh, height + CUT, house), stairs: plan_mesh::stairs(&mesh, &walk) })
    }).collect();
    Built { model: Arc::new(Model { mesh, holes }), floors, house: [house.lo[0], house.lo[1], house.hi[0], house.hi[1]], main: [main.lo[0], main.lo[1], main.hi[0], main.hi[1]] }
}

/// The holes of a material's picture, if more than a few of its pixels are clear
fn holes_of(map_num: &str, material: &str) -> Option<Holes> {
    let tex = crate::rsb::read(&crate::texpath::drawn_texture_path(map_num, material)?).ok()?;
    let key = crate::texpath::color_key_of(material);
    let px = crate::texpath::level_texels(&tex, key);
    let alpha: Vec<u8> = px.iter().skip(3).step_by(4).copied().collect();
    let clear = alpha.iter().filter(|&&a| a < 128).count();
    (clear * 20 > alpha.len() && alpha.len() == (tex.width * tex.height) as usize).then_some(Holes { width: tex.width, height: tex.height, alpha })
}

/// Read the level at `path` for the view
fn read(path: &std::path::Path, map_num: &str, floors: Vec<(f32, Vec<[V3; 3]>)>, house: Area) -> Option<Built> {
    let level = crate::map::read(path).ok()?;
    let mut holes = std::collections::HashMap::new();
    let names: Vec<String> = level.materials.materials.iter().map(|m| m.filename.clone()).collect();
    let mesh = Mesh::of_level(&level, |m| {
        let found = names.get(m).and_then(|n| holes_of(map_num, n));
        let has = found.is_some();
        holes.extend(found.map(|h| (m as u32, h)));
        has
    });
    (!mesh.faces.is_empty()).then(|| build(mesh, holes, floors, house))
}

impl PlanPage {
    /// Whether the map shown is tilted or looked from
    pub fn tilted(&self) -> bool {
        self.view.is_some_and(|v| v.pitch > 0.0 || v.look.is_some())
    }

    /// Ask for the 3D view, or for the flat map
    pub fn set_solid(&mut self, on: bool) {
        self.solid.look = None;
        if let Some(v) = &mut self.view {
            v.look = None;
        }
        if !on {
            (self.solid.walk, self.playing) = (None, None);
        }
        if on && self.solid.cannot() {
            self.message = Some(CANNOT.to_string());
            return;
        }
        self.solid.want = on;
        self.solid.fit_wanted = on && !self.solid.own_zoom && self.solid.fit.is_none();
        // Where he has moved the 3D view to, the flat map goes too
        if let Some((v, fit)) = self.view.as_ref().zip(self.solid.fit.as_mut()).filter(|(v, f)| !on && v.centre != f.solid.1) {
            (fit.flat.1, fit.solid.1) = (v.centre, v.centre);
        }
        if on && matches!(self.solid.load, Load::Not) {
            let Some(map) = self.map() else { return };
            let (floors, area) = floors_of(&map.scene);
            let (path, map_num) = (map.map_path.clone(), map.map_num.clone());
            self.solid.load = match path.zip(area) {
                Some((path, house)) => {
                    let (tell, told) = channel();
                    let thread = std::thread::Builder::new().name("plan-3d".to_string()).spawn(move || {
                        let _ = tell.send(read(&path, &map_num, floors, house));
                    });
                    if thread.is_ok() { Load::Loading(told) } else { Load::Failed }
                }
                None => Load::Failed,
            };
        }
    }

    /// One frame of the view: the level when it is read, the tilt and the floor gliding, and the
    /// page's view set to match. `still`: nothing moves by itself (reduced motion)
    pub fn solid_step(&mut self, dt: f32, still: bool) {
        if let Load::Loading(told) = &self.solid.load {
            match told.try_recv() {
                Ok(Some(b)) => self.solid.load = Load::Ready(Arc::new(b)),
                Ok(None) | Err(TryRecvError::Disconnected) => self.solid.load = Load::Failed,
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.solid.cannot() && (self.solid.want || self.solid.look.is_some()) {
            (self.solid.want, self.solid.look, self.solid.t) = (false, None, 0.0);
            self.message = Some(CANNOT.to_string());
        }
        let goal = if self.solid.want && self.solid.built().is_some() { 1.0 } else { 0.0 };
        let step = if still { 1.0 } else { dt / TILT_SECONDS };
        let was = self.solid.t;
        self.solid.t = if self.solid.t < goal { (self.solid.t + step).min(goal) } else { (self.solid.t - step).max(goal) };
        let height = self.heights().get(self.ed.floor).copied().unwrap_or(0.0);
        let glide = if still { 1.0 } else { (dt / plan_map::GLIDE).min(1.0) };
        let ground = match self.solid.ground {
            Some(g) if self.solid.t > 0.0 && (height - g).abs() > 1.0 => g + (height - g) * glide,
            _ => height,
        };
        self.solid.ground = Some(ground);
        let pitch = if self.solid.t > 0.0 { (self.solid.tilt * self.solid.t).max(plan_map::PITCH_MIN) } else { 0.0 };
        self.walk_keep();
        // Another point chosen, by whatever way, is the one looked from
        if self.solid.look.is_some_and(|l| l.team == self.ed.team && self.ed.chosen().is_some_and(|k| k != l.k)) {
            self.follow_look();
        }
        // The point looked from may be gone, or another team chosen
        if self.solid.look.is_some_and(|l| l.team != self.ed.team || l.k >= self.ed.placed(l.team).len()) {
            self.solid.look = None;
        }
        let look = self.solid.look.and_then(|l| self.look_cam(&l));
        if let Some(v) = &mut self.view {
            (v.pitch, v.ground, v.look) = (pitch, ground, look);
        }
        self.fit_step(was);
    }

    /// The zoom and middle that show the building and the chosen team's route on the shown floor
    fn fitted(&self) -> Option<(f32, [f32; 2])> {
        let house = self.solid.built()?.main;
        let mut v = self.view?;
        (v.pitch, v.ground, v.look) = (self.solid.tilt, self.heights().get(self.ed.floor).copied().unwrap_or(v.ground), None);
        let mut points = vec![[house[0], house[1]], [house[2], house[1]], [house[2], house[3]], [house[0], house[3]]];
        points.extend(self.ed.chain(self.ed.team).iter().filter(|q| self.floor_of(q.at) == Some(self.ed.floor)).map(|q| [q.at[0], q.at[2]]));
        v.fit(&points, KEEP * v.u);
        Some((v.ppu, v.centre))
    }

    /// Fit the first 3D view, and take the zoom along with the tilt, `was` being how far it was
    fn fit_step(&mut self, was: f32) {
        if self.solid.want && self.solid.fit_wanted {
            if let Some((v, solid)) = self.view.zip(self.fitted()) {
                self.solid.fit = Some(Fit { flat: (v.ppu, v.centre), solid });
                self.solid.fit_wanted = false;
            }
        }
        let k = self.solid.t;
        let chosen = self.ed.chosen_point().map(|p| p.at);
        if let Some((fit, v)) = self.solid.fit.zip(self.view.as_mut()).filter(|_| k != was) {
            let (a, b) = (fit.flat, fit.solid);
            // Both ends exactly; between them by a share of the zoom, as a held zoom goes
            v.ppu = if k <= 0.0 { a.0 } else if k >= 1.0 { b.0 } else { a.0 * (b.0 / a.0).powf(k) };
            v.centre = [0, 1].map(|i| a.1[i] + (b.1[i] - a.1[i]) * k);
            if let Some(at) = chosen.filter(|_| self.mouse.is_none()) {
                self.cursor = v.to_screen([at[0], at[2]]);
            }
        }
        if !self.solid.want && k <= 0.0 {
            self.solid.fit = None;
        }
    }

    /// The player set the zoom: it is his from now on
    pub(super) fn zoom_is_his(&mut self) {
        (self.solid.own_zoom, self.solid.fit_wanted, self.solid.fit) = (true, false, None);
    }

    fn look_cam(&self, l: &Look) -> Option<LookCam> {
        let foot = match self.walker() {
            Some(feet) => feet,
            None => self.foot(self.ed.placed(l.team).get(l.k)?.at),
        };
        Some(LookCam { eye: [foot[0], foot[1] + EYE, foot[2]], yaw: l.yaw, rise: l.rise, fov: l.fov })
    }


    /// Tilt the 3D view further towards level, or back towards straight down, in radians
    pub fn tilt_by(&mut self, by: f32) {
        if self.solid.want && self.solid.look.is_none() {
            self.solid.set_tilt(self.solid.tilt + by);
            if let Some(v) = self.view.as_mut().filter(|v| v.pitch > 0.0) {
                v.pitch = self.solid.tilt * self.solid.t;
            }
        }
    }

    /// The mission's first turn and the tilt the view starts at
    pub fn straighten(&mut self) {
        if let Some(yaw) = self.map().map(|m| m.camera.yaw) {
            if let Some(v) = &mut self.view {
                v.yaw = yaw;
            }
        }
        self.solid.set_tilt(TILT_FIRST);
    }

    /// The floor under a point of the plan, which the file keeps at a man's middle
    pub fn foot(&self, at: V3) -> V3 {
        let under = self.map().and_then(|m| {
            let floor = m.level_of(at)?;
            m.scene.floor_hit(floor, [at[0], at[1] + 1.0, at[2]], [0.0, -1.0, 0.0], |p| p)
        });
        under.unwrap_or(at)
    }

    /// The floor spot a place of the screen means: on the flat map the ground there (the shown
    /// floor's first); on the 3D view the shown floor the eye's line through it meets, so a click
    /// on a wall is the floor behind it, and another floor never answers. To a whole unit, so
    /// that the same spot makes the same plan on either view
    pub fn spot_under(&self, s: [f32; 2]) -> Option<V3> {
        let v = self.view?;
        let whole = |x: f32, z: f32| [x.round(), z.round()];
        match v.ray(s) {
            None => {
                let at = v.to_map(s);
                self.floor_at(whole(at[0], at[1])).or_else(|| self.floor_at(at))
            }
            Some((eye, dir)) => {
                let hit = self.map()?.scene.floor_hit(self.ed.floor, eye, dir, |p| p)?;
                self.floor_on(self.ed.floor, whole(hit[0], hit[2])).or(Some(hit))
            }
        }
    }

    /// Whether the camera sees a place: nothing of the level as drawn stands before it
    pub fn seen(&self, v: &View, p: V3) -> bool {
        let (Some(built), Some(eye)) = (self.solid.built(), v.eye()) else { return true };
        match v.look {
            Some(_) => !built.model.mesh.hidden(eye, p, |_, _| true),
            None => {
                let cut = v.ground + CUT;
                let mesh = &built.model.mesh;
                !mesh.hidden(eye, p, |k, y| y <= cut && !mesh.faces[k].plant)
            }
        }
    }

    /// Look from the chosen point: along the next leg, or at its aim if it has one
    pub fn look_from(&mut self) {
        let Some(k) = self.ed.chosen() else { return };
        if self.solid.cannot() {
            self.message = Some(CANNOT.to_string());
            return;
        }
        if !self.solid.want {
            self.set_solid(true);
        }
        let team = self.ed.team;
        let Some(point) = self.ed.placed(team).get(k).map(|q| (q.at, q.plain(), q.id)) else { return };
        let (at, plain, id) = point;
        let chain = self.ed.chain(team);
        let next = chain.iter().position(|q| q.id == id).and_then(|i| chain.get(i + 1).map(|q| q.at).or_else(|| i.checked_sub(1).map(|j| [2.0 * at[0] - chain[j].at[0], at[1], 2.0 * at[2] - chain[j].at[2]])));
        let aimed = matches!(plain.action, crate::plan::write::Action::Snipe | crate::plan::write::Action::Cover);
        let towards = if aimed { Some(plain.aim) } else { next };
        // The game map's turn: forward is (-sin, cos)
        let yaw = towards.map_or_else(|| self.view.map_or(0.0, |v| v.yaw), |to| (-(to[0] - at[0])).atan2(to[2] - at[2]));
        self.solid.walk = None;
        self.solid.look = Some(Look { team, k, yaw, rise: 0.0, fov: LOOK_FOV });
    }

    /// Turn LOOK about: radians to the right and up
    pub fn look_about(&mut self, right: f32, up: f32) {
        if let Some(l) = &mut self.solid.look {
            l.yaw = (l.yaw + right).rem_euclid(std::f32::consts::TAU);
            l.rise = (l.rise + up).clamp(-LOOK_UP_MOST, LOOK_UP_MOST);
        }
    }

    /// Zoom LOOK: below 1 is closer
    pub fn look_zoom(&mut self, by: f32) {
        if let Some(l) = &mut self.solid.look {
            l.fov = (l.fov * by).clamp(LOOK_FOV_LEAST, LOOK_FOV_MOST);
        }
    }

    /// The previous or next point's view, kept looking
    pub fn look_step(&mut self, forward: bool) {
        let Some(l) = self.solid.look else { return };
        let count = self.ed.placed(l.team).len();
        let k = if forward { (l.k + 1).min(count.saturating_sub(1)) } else { l.k.saturating_sub(1) };
        if k != l.k {
            self.ed.choose(k);
            self.follow_look();
        }
    }

    /// LOOK goes to the chosen point, its floor shown
    pub(super) fn follow_look(&mut self) {
        if let Some(f) = self.ed.chosen_point().and_then(|p| self.floor_of(p.at)) {
            self.ed.floor = f;
        }
        self.look_from();
    }

    /// Where LOOK's middle meets the level: the first face of it, with the door by the point out of
    /// the way for a throw
    pub fn look_hit(&self) -> Option<V3> {
        let cam = self.view?.look?;
        let built = self.solid.built()?;
        let (eye, dir) = (cam.eye, cam.forward());
        let throwing = self.carry.is_some_and(|c| c.kind.is_some());
        let mesh = &built.model.mesh;
        let keep = |k: usize, y: f32| {
            let f = &mesh.faces[k];
            !(throwing && f.door && (f.p[0][0] - eye[0]).hypot(f.p[0][2] - eye[2]) < super::plan_page::DOOR_AIM && y < eye[1] + CUT)
        };
        let (far, _) = mesh.first_hit(eye, dir, plan_map::FAR, keep)?;
        Some([0, 1, 2].map(|i| eye[i] + dir[i] * far))
    }

    /// What LOOK's aim is for, in words, and whether it can be done: "Cover from Blue 7, 12 m"
    pub fn look_words(&self) -> Option<(String, bool)> {
        let l = self.solid.look?;
        let carry = self.carry.filter(|c| c.aim)?;
        let hit = self.look_hit()?;
        let cam = self.view?.look?;
        let away = (hit[0] - cam.eye[0]).hypot(hit[2] - cam.eye[2]);
        let kind = carry.kind.or_else(|| self.ed.spot_throw().map(|t| t.0));
        let order = match (kind, self.ed.plain().map(|p| p.action)) {
            (Some(1), _) => "Flashbang",
            (Some(_), _) => "Frag",
            (None, Some(crate::plan::write::Action::Snipe)) => "Snipe",
            _ => "Cover",
        };
        let mut words = format!("{order} from {} {}, {} m", TEAM_NAMES[l.team], l.k + 1, (away / 100.0).round());
        let mut can = true;
        if let Some(kind) = kind {
            let grenade = if kind == 1 { crate::plan::steps::Grenade::Flashbang } else { crate::plan::steps::Grenade::FragGrenade };
            let why = super::plan_worker::no_throw(cam.eye, hit, grenade);
            if why == super::plan_worker::Why::TooFar {
                can = false;
                words = format!("{words}: {}", why.words(&format!("{} {}", TEAM_NAMES[l.team], l.k + 1), ""));
            }
        }
        Some((words, can))
    }

    /// The floors' area as the shot takes it, and the map
    pub fn solid_map(&self) -> Option<(&PlanMap, &Arc<Built>)> {
        self.map().zip(self.solid.built())
    }
}

/// Said when this computer cannot draw the view
pub const CANNOT: &str = "This computer cannot draw the 3D view here.";
/// Said while the level is read for it
pub const LOADING: &str = "Loading the 3D view.";

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::launcher::plan_input::Frame;
    use crate::launcher::plan_view::{KEEP, ZOOM_IN, ZOOM_OUT};

    type P = [f32; 2];
    use crate::launcher::plan_layout::{layout, Layout};
    use crate::launcher::plan_page::tests::page;
    use crate::launcher::plan_page::Level;
    use crate::map_view::{FloorPlan, RoomPlan};
    use crate::shell::plan_map::MapInfo;

    fn l() -> Layout {
        layout(1920.0, 1080.0, 4, 0, 4)
    }

    /// Ground floor at 0 (x, z -1000..1000), a floor above it at 400 over the same ground, and a
    /// wall 300 high across the ground floor at x = 0
    pub(crate) fn walled() -> PlanPage {
        let square = |level: f32, height: f32, east: f32| {
            let c = |x, z| [x, height, z];
            FloorPlan { level, height, tris: vec![[c(-1000.0, -1000.0), c(east, -1000.0), c(east, 1000.0)], [c(-1000.0, -1000.0), c(east, 1000.0), c(-1000.0, 1000.0)]], ..FloorPlan::default() }
        };
        let rooms = vec![RoomPlan { name: "a".into(), floors: vec![square(1.0, 0.0, 1000.0), square(2.0, 400.0, 3000.0)] }];
        let names = vec!["a".to_string()];
        let scene = Scene::new(rooms, &[(1.0, 0.0, names.clone()), (2.0, 400.0, names)]);
        let (floors, area) = floors_of(&scene);
        let mesh = Mesh::new(crate::launcher::plan_mesh::tests::quad([0.0, 0.0, -1000.0], [0.0, 0.0, 1000.0], [0.0, 300.0, 1000.0], [0.0, 300.0, -1000.0], [-1.0, 0.0, 0.0]).to_vec());
        let mut p = page();
        p.level = Level::Ready(Box::new(PlanMap::new(&MapInfo::default(), scene)));
        p.solid = Solid::with_built(build(mesh, Default::default(), floors, area.expect("floors")));
        p.view = Some(View::new(l().map, l().u, [0.0; 2], 0.0));
        p.ed.floor = 0;
        p
    }

    /// The 3D view of `walled`, tilted right in by `degrees`
    pub(crate) fn tilted(degrees: f32) -> PlanPage {
        let mut p = walled();
        p.solid.tilt = degrees.to_radians();
        p.set_solid(true);
        p.solid_step(1.0, false);
        p
    }

    #[test]
    fn a_wall_hides_the_floor_behind_it_from_the_3d_view() {
        let mut p = tilted(60.0);
        let v = p.view.as_mut().unwrap();
        (v.yaw, v.centre) = (1.5 * std::f32::consts::PI, [0.0, 0.0]);
        let v = *v;
        assert!(!p.seen(&v, [100.0, 5.0, 0.0]), "that floor is behind the wall");
        assert!(p.seen(&v, [-200.0, 5.0, 0.0]), "this side of it is not");
    }

    #[test]
    fn the_building_is_the_floor_that_has_something_over_it_else_all_of_it() {
        let tri = |x: [f32; 2]| [[x[0], 0.0, 0.0], [x[1], 0.0, 0.0], [x[1], 0.0, 100.0]];
        let floors = vec![(0.0, vec![tri([0.0, 100.0]), tri([5000.0, 5100.0])])];
        let all = Area::of(floors.iter().flat_map(|f| f.1.iter())).expect("floors");
        let roof = crate::launcher::plan_mesh::tests::quad([-50.0, 300.0, -50.0], [150.0, 300.0, -50.0], [150.0, 300.0, 150.0], [-50.0, 300.0, 150.0], [0.0, -1.0, 0.0]);
        let under = build(Mesh::new(roof.to_vec()), Default::default(), floors.clone(), all);
        assert_eq!(under.house, [0.0, 0.0, 100.0, 100.0]);
        let open = build(Mesh::new(Vec::new()), Default::default(), floors, all);
        assert_eq!(open.house, [0.0, 0.0, 5100.0, 100.0]);
    }

    #[test]
    fn a_click_on_a_wall_gives_the_floor_behind_it_and_another_floor_never_answers() {
        for degrees in [1.0, 36.0, 60.0] {
            let p = tilted(degrees);
            let v = p.view.unwrap();
            assert!(v.pitch > 0.0, "tilted");
            for at in [[300.0, 100.0], [-200.0, -300.0]] {
                let spot = p.spot_under(v.screen_of([at[0], 0.0, at[1]])).expect("floor there");
                assert_eq!([spot[0], spot[1], spot[2]], [at[0], 0.0, at[1]], "{degrees}");
            }
        }
        // Looking across the wall from its west side (the yaw that has +x ahead), its face covers
        // floor behind it: the click is that floor, not the wall
        let mut p = tilted(60.0);
        let v = p.view.as_mut().unwrap();
        (v.yaw, v.centre) = (1.5 * std::f32::consts::PI, [0.0, 0.0]);
        let v = *v;
        let spot = p.spot_under(v.screen_of([0.0, 150.0, 0.0])).expect("floor behind");
        assert!(spot[0] > 100.0 && spot[1] == 0.0, "{spot:?}");
        // Past the ground floor's edge there is nothing, though the floor above lies under the cursor
        p.ed.floor = 0;
        assert_eq!(p.spot_under(v.screen_of([2000.0, 400.0, 0.0])), None);
    }

    #[test]
    fn look_stands_at_the_point_at_a_mans_eye_height_and_faces_the_next_leg() {
        let mut p = tilted(36.0);
        p.ed.choose(1);
        p.look_from();
        p.solid_step(0.016, false);
        let cam = p.view.unwrap().look.expect("looking");
        assert_eq!(cam.eye, [100.0, EYE, 0.0]);
        let ahead = cam.forward();
        assert!(ahead[0] > 0.99, "east, to the third point: {ahead:?}");
    }

    #[test]
    fn the_cameras_place_survives_flat_3d_and_look() {
        let mut p = walled();
        p.ed.choose(1);
        let before = p.view.map(|v| (v.centre, v.yaw, v.ppu));
        p.set_solid(true);
        p.solid_step(0.1, false);
        assert!(p.view.unwrap().pitch > 0.0 && p.view.unwrap().pitch < p.solid.tilt, "tilting in");
        p.solid_step(1.0, false);
        assert!((p.view.unwrap().pitch - p.solid.tilt).abs() < 1e-5);
        p.set_solid(false);
        p.solid_step(1.0, false);
        assert_eq!(p.view.unwrap().pitch, 0.0);
        assert_eq!(p.view.map(|v| (v.centre, v.yaw, v.ppu)), before);
        // With nothing moving by itself it switches at once
        p.set_solid(true);
        p.solid_step(0.001, true);
        assert_eq!(p.solid.t, 1.0);
    }

    #[test]
    fn a_level_with_nothing_to_cut_stays_flat_and_says_so() {
        let mut p = walled();
        p.solid = Solid::default();
        p.set_solid(true);
        p.solid_step(1.0, false);
        assert!(p.view.unwrap().pitch == 0.0 && p.solid.cannot());
        assert_eq!(p.message.as_deref(), Some(CANNOT));
    }

    /// How many of the map box's two ways the building and the shown floor's route fill, all of
    /// them having to be inside it
    fn filled(p: &PlanPage) -> (bool, f32) {
        let v = p.view.unwrap();
        let house = p.solid.built().unwrap().house;
        let mut spots: Vec<P> = [(house[0], house[1]), (house[2], house[1]), (house[2], house[3]), (house[0], house[3])].map(|(x, z)| v.screen_of([x, v.ground, z])).to_vec();
        spots.extend(p.ed.chain(p.ed.team).iter().filter(|q| p.floor_of(q.at) == Some(p.ed.floor)).map(|q| v.screen_of(p.foot(q.at))));
        let inside = spots.iter().all(|s| s[0] >= v.rect.x && s[0] <= v.rect.right() && s[1] >= v.rect.y && s[1] <= v.rect.bottom());
        let span = |k: usize| spots.iter().map(|s| s[k]).fold(f32::MIN, f32::max) - spots.iter().map(|s| s[k]).fold(f32::MAX, f32::min);
        (inside, (span(0) / (v.rect.w - 2.0 * KEEP * v.u)).max(span(1) / (v.rect.h - 2.0 * KEEP * v.u)))
    }

    fn to_3d(p: &mut PlanPage, on: bool) {
        p.set_solid(on);
        p.solid_step(1.0, false);
    }

    fn zoom_of(p: &PlanPage) -> (f32, P) {
        let v = p.view.unwrap();
        (v.ppu, v.centre)
    }

    fn wheel(p: &mut PlanPage) {
        let r = p.view.unwrap().rect;
        p.input(&l(), &Frame { pointer: Some([r.x + r.w / 2.0, r.y + r.h / 2.0]), wheel: 1.0, ..Frame::default() });
    }

    #[test]
    fn the_first_3d_view_has_the_building_and_the_route_filling_the_map() {
        // Both ways round: the map's box is wide, and the floors are twice as wide as deep
        for (start, yaw) in [(ZOOM_IN, 0.0), (ZOOM_OUT, 0.0), (ZOOM_IN, std::f32::consts::FRAC_PI_2), (ZOOM_OUT, std::f32::consts::FRAC_PI_2)] {
            let mut p = walled();
            p.view.as_mut().unwrap().yaw = yaw;
            p.view.as_mut().unwrap().ppu = start * l().u;
            // The tilt a launch starts at, not what another test last left
            p.solid.tilt = TILT_FIRST;
            to_3d(&mut p, true);
            let (inside, part) = filled(&p);
            assert!(inside && part > 0.9, "{inside} {part} from {start} turned {yaw}");
        }
    }

    #[test]
    fn the_flat_map_gets_its_own_zoom_back() {
        let mut p = walled();
        p.view.as_mut().unwrap().ppu = ZOOM_IN * l().u;
        let flat = zoom_of(&p);
        to_3d(&mut p, true);
        assert_ne!(zoom_of(&p), flat);
        to_3d(&mut p, false);
        assert_eq!(zoom_of(&p), flat);
        // And the 3D view is fitted again
        to_3d(&mut p, true);
        assert!(filled(&p).0);
    }

    #[test]
    fn a_zoom_the_player_set_is_kept_when_he_switches() {
        // Set on the flat map
        let mut p = walled();
        wheel(&mut p);
        let set = p.view.unwrap().ppu;
        to_3d(&mut p, true);
        assert_eq!(p.view.unwrap().ppu, set);
        to_3d(&mut p, false);
        assert_eq!(p.view.unwrap().ppu, set);
        // Set on the 3D view
        let mut p = walled();
        to_3d(&mut p, true);
        wheel(&mut p);
        let set = p.view.unwrap().ppu;
        to_3d(&mut p, false);
        assert_eq!(p.view.unwrap().ppu, set);
        to_3d(&mut p, true);
        assert_eq!(p.view.unwrap().ppu, set);
    }

    #[test]
    fn the_3d_view_sees_past_a_plant_and_look_does_not() {
        let mut p = tilted(60.0);
        let mut faces = crate::launcher::plan_mesh::tests::quad([0.0, 0.0, -1000.0], [0.0, 0.0, 1000.0], [0.0, 300.0, 1000.0], [0.0, 300.0, -1000.0], [-1.0, 0.0, 0.0]).to_vec();
        faces.iter_mut().for_each(|f| f.plant = true);
        let (floors, area) = floors_of(&p.map().unwrap().scene);
        p.solid = Solid { want: true, t: 1.0, ..Solid::with_built(build(Mesh::new(faces), Default::default(), floors, area.expect("floors"))) };
        let v = p.view.as_mut().unwrap();
        (v.yaw, v.centre) = (1.5 * std::f32::consts::PI, [0.0, 0.0]);
        let mut v = *v;
        assert!(p.seen(&v, [100.0, 5.0, 0.0]), "a plant is not drawn from above");
        v.look = Some(LookCam { eye: [-200.0, EYE, 0.0], yaw: 0.0, rise: 0.0, fov: LOOK_FOV });
        assert!(!p.seen(&v, [100.0, EYE, 0.0]), "a man at eye height sees the plant");
    }

    #[test]
    fn the_first_view_is_of_the_largest_roofed_part_not_of_a_shed_far_off() {
        let tri = |x: [f32; 2]| [[x[0], 0.0, 0.0], [x[1], 0.0, 0.0], [x[1], 0.0, 100.0]];
        // A hall of two triangles side by side, and a shed far off
        let floors = vec![(0.0, vec![tri([0.0, 300.0]), tri([300.0, 600.0]), tri([5000.0, 5100.0])])];
        let all = Area::of(floors.iter().flat_map(|f| f.1.iter())).expect("floors");
        let roof = crate::launcher::plan_mesh::tests::quad([-50.0, 300.0, -50.0], [5150.0, 300.0, -50.0], [5150.0, 300.0, 150.0], [-50.0, 300.0, 150.0], [0.0, -1.0, 0.0]);
        let built = build(Mesh::new(roof.to_vec()), Default::default(), floors, all);
        assert_eq!((built.main, built.house), ([0.0, 0.0, 600.0, 100.0], [0.0, 0.0, 5100.0, 100.0]));
    }

    #[test]
    fn a_plant_over_a_floor_does_not_make_it_the_building() {
        let tri = |x: [f32; 2]| [[x[0], 0.0, 0.0], [x[1], 0.0, 0.0], [x[1], 0.0, 100.0]];
        let floors = vec![(0.0, vec![tri([0.0, 100.0]), tri([5000.0, 5100.0])])];
        let all = Area::of(floors.iter().flat_map(|f| f.1.iter())).expect("floors");
        let mut crown = crate::launcher::plan_mesh::tests::quad([-50.0, 300.0, -50.0], [150.0, 300.0, -50.0], [150.0, 300.0, 150.0], [-50.0, 300.0, 150.0], [0.0, -1.0, 0.0]).to_vec();
        crown.iter_mut().for_each(|f| f.plant = true);
        assert_eq!(build(Mesh::new(crown), Default::default(), floors, all).house, [0.0, 0.0, 5100.0, 100.0]);
    }
}
