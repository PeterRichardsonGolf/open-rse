//! Mission vehicles in play: boarding, driving a plan's paths, men in the way, being shot, and
//! the driver going down.

use std::path::Path;
use std::rc::Rc;

use anyhow::{Context, Result};

use super::{next_rng, Cause, Event, Occupant, Shooter, Side, Sim, SoundBy, Wound};
use crate::collision::Blocker;
use crate::combat;
use crate::door::ACTOR_RADIUS;
use crate::glass::Kind;
use crate::map::{self, Model};
use crate::mission::CarStep;
use crate::vehicle::{self, Footprint, Pose, Spec};
pub use crate::vehicle::{CarSnap, State, Why};

type V3 = [f32; 3];

/// An engine's hit points
pub(super) const ENGINE_POINTS: i32 = 9;
/// The name of the collision faces that are a truck's fuel
const FUEL_FACES: &str = "staticexplosion";
/// The explosion of a vehicle's fuel
const FUEL_BLAST: &str = "Large Spherical";
/// Under `Sim::objective_objects`: fuel whose first group's box holds more than this explodes with `FUEL_BLAST`, drawn at
/// that size; any other with the small blast
const FUEL_BIG: f32 = 1_000_000.0;
const FUEL_BIG_SIZE: f32 = 2.0;
const FUEL_SMALL: (&str, f32) = ("Small Spherical", 1.0);
/// The pieces a fuel's explosion throws, and how far from the box's middle they start, along the world's axes
const FUEL_PIECES: [&str; 4] = ["wdoorchunk0.sob", "wdoorchunk1.sob", "wdoorchunk2.sob", "wdoorchunk3.sob"];
const FUEL_PIECE_SIZE: f32 = 1.0;
const FUEL_PIECE_AWAY: f32 = 100.0;
const FUEL_PIECE_UP: f32 = 200.0;
/// A dead driver's horn: the one meant for a vehicle whose running sound is this, and everyone else's
const TRUCK_RUNS: &str = "l_v2ton.wav";
const TRUCK_HORN: &str = "l_vhrn3.wav";
const HORN: &str = "l_vhrn1.wav";
/// Full within the first of these, silent past the second
const HORN_RANGE: (f32, f32) = (1000.0, 10000.0);

/// How far along unit `dir` from `from` a ray comes into the box of two corners, 0 from inside it
fn ray_box(from: V3, dir: V3, (a, b): (V3, V3)) -> Option<f32> {
    let (mut near, mut far) = (0.0f32, f32::INFINITY);
    for k in 0..3 {
        let (low, high) = (a[k].min(b[k]), a[k].max(b[k]));
        if dir[k] == 0.0 {
            if from[k] < low || from[k] > high {
                return None;
            }
            continue;
        }
        let (p, q) = ((low - from[k]) / dir[k], (high - from[k]) / dir[k]);
        (near, far) = (near.max(p.min(q)), far.min(p.max(q)));
    }
    (near <= far).then_some(near)
}
/// Seconds between two runs of a vehicle's brain
const THINK: f32 = 0.1;
/// Seconds from a path's end to the next run
const PATH_END: f32 = 0.01;
/// How far along its path a vehicle steers
const LOOK_AHEAD: f32 = 130.0;
/// The most it turns in one run of its brain, in radians
const MOST_TURN: f32 = std::f32::consts::PI / 18.0;
/// At this speed or more a man it meets is killed
const RUN_OVER: f32 = 600.0;
/// A man it meets is pushed by its own step times this
const PUSH: f32 = 1.2;
/// The floor under it is looked for from this far above
const FLOOR_FROM: f32 = 200.0;
/// A bullet goes through its body against this times its armor
const BODY_RESISTANCE: f32 = 1.5;
/// Radians its wheels turn for each second and unit of speed
const WHEEL_TURN: f32 = 0.1;

/// A face of a vehicle's model, in the vehicle's axes
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub v: [V3; 3],
    pub normal: V3,
    /// Bullets pass it (`gunpass`)
    pub passes: bool,
    /// The truck's fuel (`staticexplosion`)
    pub explodes: bool,
}

impl Face {
    fn hit(&self, from: V3, dir: V3) -> Option<f32> {
        // Only a face turned to the shooter
        let faces = self.normal[0] * dir[0] + self.normal[1] * dir[1] + self.normal[2] * dir[2] < 0.0;
        (faces && !self.passes).then(|| combat::ray_triangle(from, dir, self.v[0], self.v[1], self.v[2])).flatten()
    }
}

/// A vehicle's model as play meets it
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hull {
    pub min: V3,
    pub max: V3,
    pub faces: Vec<Face>,
    /// The box round its first group of fuel faces
    pub fuel_box: Option<(V3, V3)>,
}

impl Hull {
    /// A closed box, its faces turned outwards
    pub fn of_box(min: V3, max: V3) -> Hull {
        let mut faces = Vec::new();
        for axis in 0..3 {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            for (side, sign) in [(min[axis], -1.0), (max[axis], 1.0)] {
                let mut normal = [0.0; 3];
                normal[axis] = sign;
                let corner = |a: f32, b: f32| {
                    let mut p = [0.0; 3];
                    (p[axis], p[u], p[v]) = (side, a, b);
                    p
                };
                let c = [corner(min[u], min[v]), corner(max[u], min[v]), corner(max[u], max[v]), corner(min[u], max[v])];
                faces.push(Face { v: [c[0], c[1], c[2]], normal, passes: false, explodes: false });
                faces.push(Face { v: [c[0], c[2], c[3]], normal, passes: false, explodes: false });
            }
        }
        Hull { min, max, faces, fuel_box: None }
    }

    /// A model's faces and extents, placed at `at` turned `turn` degrees about the upright
    pub fn of_model(model: &Model, at: V3, turn: f32, passes: impl Fn(&str) -> bool) -> Hull {
        let pose = Pose { at, yaw: turn.to_radians(), up: [0.0, 1.0, 0.0] };
        let mut hull = Hull { min: [f32::INFINITY; 3], max: [f32::NEG_INFINITY; 3], faces: Vec::new(), fuel_box: None };
        for o in &model.geometries.objects {
            if hull.fuel_box.is_none() {
                // The first group of the model's named for the fuel
                let corners = o.collision_groups.iter()
                    .filter(|g| g.name.to_ascii_lowercase().starts_with(FUEL_FACES))
                    .map(|g| g.indices.iter().filter_map(|&i| o.tags.get(i as usize))
                        .filter_map(|t| o.object_datas.get(t.coord2.2 as usize)?.faces.face_indices.get(t.face_index_1 as usize))
                        .flat_map(|f| [f.0, f.1, f.2])
                        .filter_map(|v| o.vertices.get(v as usize))
                        .map(|v| pose.world([v.x, v.y, v.z]))
                        .collect::<Vec<V3>>())
                    .find(|c| !c.is_empty());
                hull.fuel_box = corners.map(|c| c.iter().fold(([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]), |(lo, hi), p| {
                    (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k])))
                }));
            }
            // The collision faces of a group named for the fuel, by their mesh and place in it
            let fuel: std::collections::HashSet<(u16, usize)> = o.collision_groups.iter()
                .filter(|g| g.name.to_ascii_lowercase().starts_with(FUEL_FACES))
                .flat_map(|g| g.indices.iter().filter_map(|&i| o.tags.get(i as usize)))
                .map(|t| (t.coord2.2, t.face_index_1 as usize))
                .collect();
            let points: Vec<V3> = o.vertices.iter().map(|v| pose.world([v.x, v.y, v.z])).collect();
            for p in &points {
                for k in 0..3 {
                    hull.min[k] = hull.min[k].min(p[k]);
                    hull.max[k] = hull.max[k].max(p[k]);
                }
            }
            for (mesh, data) in o.object_datas.iter().enumerate() {
                let passes = model.materials.materials.get(data.material as usize).is_some_and(|m| passes(&m.filename));
                for (face, (&(a, b, c), n)) in data.faces.face_indices.iter().zip(&data.faces.normals).enumerate() {
                    let (Some(&a), Some(&b), Some(&c)) = (points.get(a as usize), points.get(b as usize), points.get(c as usize)) else { continue };
                    hull.faces.push(Face { v: [a, b, c], normal: pose.turn([n.x, n.y, n.z]), passes, explodes: fuel.contains(&(mesh as u16, face)) });
                }
            }
        }
        hull
    }

    fn footprint(&self) -> Footprint {
        Footprint { min: [self.min[0], self.min[2]], max: [self.max[0], self.max[2]] }
    }

    /// The nearest face a ray from `from` along `dir` strikes, both in the vehicle's axes
    fn hit(&self, from: V3, dir: V3) -> Option<f32> {
        self.faces.iter().filter_map(|f| f.hit(from, dir)).min_by(f32::total_cmp)
    }

    /// The face a ray strikes first, and how far
    fn face_hit(&self, from: V3, dir: V3) -> Option<(f32, &Face)> {
        self.faces.iter().filter_map(|f| Some((f.hit(from, dir)?, f))).min_by(|a, b| a.0.total_cmp(&b.0))
    }
}

/// A sound a vehicle keeps up
#[derive(Clone, Debug, PartialEq)]
pub struct CarLoop {
    pub car: usize,
    pub horn: bool,
    pub name: String,
    pub at: V3,
    pub on: bool,
    /// Full within the first, silent past the second
    pub range: (f32, f32),
}

/// What a vehicle is, which does not change as it is played
#[derive(Clone, Debug)]
pub struct Def {
    pub record: crate::mission::Vehicle,
    pub spec: Spec,
    pub hull: Hull,
    /// Its panes, placed in its axes
    pub panes: Vec<(Kind, Hull)>,
    /// Each wheel's box, placed in its axes, in the file's order
    pub wheels: Vec<Hull>,
    /// The damaged model, where the game has its file
    pub wreck: Option<Hull>,
}

/// A vehicle in play
#[derive(Clone, Debug)]
pub struct Car {
    pub def: Rc<Def>,
    pub pose: Pose,
    pub speed: f32,
    /// How far its wheels have turned, in radians
    pub wheel: f32,
    pub state: State,
    /// The man in each seat, by his number among the characters; the first drives
    pub seats: Vec<Option<usize>>,
    /// The men the mission names as its passengers
    pub passengers: Vec<usize>,
    /// Waiting for a man in its way
    pub waiting: bool,
    /// Its panes broken
    pub broken: Vec<bool>,
    /// The hit points of each engine
    pub engines: Vec<i32>,
    /// The wheels burst
    pub burst: Vec<bool>,
    pub destroyed: bool,
    /// A dead driver leans on the horn
    pub horn: bool,
    hits: Vec<u32>,
    /// Its driver was killed so that he falls on the horn once he is down
    horn_due: bool,
    /// The path it is on, for the squeal as it starts on the next
    path: Option<usize>,
    /// The men it has been said to push, so that each is said once
    pushed: Vec<(bool, usize)>,
    /// The speed it drives at
    throttle: f32,
    step: usize,
    waypoint: usize,
    delay: f32,
    next_think: f32,
    /// Between a path's end and the next run of its brain it stands, keeping its speed
    idle: bool,
    rooms: super::WalkRooms,
    start: Pose,
}

impl Car {
    pub fn new(def: Rc<Def>, passengers: Vec<usize>) -> Car {
        let at = def.record.drive.at;
        let yaw = vehicle::heading(def.record.drive.heading);
        Car {
            pose: Pose { at, yaw, up: [0.0, 1.0, 0.0] },
            speed: 0.0,
            wheel: 0.0,
            state: State::Boarding,
            seats: vec![None; def.spec.seats.len()],
            passengers,
            waiting: false,
            broken: vec![false; def.panes.len()],
            hits: vec![0; def.panes.len()],
            engines: vec![ENGINE_POINTS; def.spec.engines.len()],
            burst: vec![false; def.spec.wheels.len()],
            destroyed: false,
            horn: false,
            horn_due: false,
            path: None,
            pushed: Vec::new(),
            throttle: def.spec.cruise,
            step: 0,
            waypoint: 0,
            delay: def.record.drive.delay,
            next_think: 0.0,
            idle: false,
            rooms: Default::default(),
            start: Pose { at, yaw, up: [0.0, 1.0, 0.0] },
            def,
        }
    }

    /// As it was when play began
    pub fn reset(&self) -> Car {
        let mut car = Car::new(self.def.clone(), self.passengers.clone());
        car.pose = self.start;
        car.start = self.start;
        car
    }

    pub fn name(&self) -> &str {
        &self.def.record.name
    }

    /// The step of its plan it is on
    pub fn step(&self) -> usize {
        self.step
    }

    /// Where its wheels and body stand in each other's way of a man walking
    pub fn blocker(&self) -> Blocker {
        Blocker { at: self.pose.at, yaw: self.pose.yaw, footprint: self.hull().footprint(), bottom: self.hull().min[1], height: self.hull().max[1], man_height: super::people::BODY_HEIGHT, gap: super::people::PUSH_GAP }
    }

    /// Its model as it is now: the damaged one once destroyed, where the game has it
    pub fn hull(&self) -> &Hull {
        self.def.wreck.as_ref().filter(|_| self.destroyed).unwrap_or(&self.def.hull)
    }

    /// The model its body is drawn with
    pub fn body_model(&self) -> &str {
        if self.destroyed { &self.def.spec.damaged } else { &self.def.spec.model }
    }

    /// The model wheel `wheel` is drawn with
    pub fn wheel_model(&self, wheel: usize) -> &str {
        let w = &self.def.spec.wheels[wheel];
        if self.burst[wheel] { &w.damaged } else { &w.model }
    }

    pub fn engine_dead(&self) -> bool {
        self.engines.iter().any(|&hp| hp < 1)
    }

    /// The nearest of its faces or unbroken panes a ray strikes: how far, and the pane if one
    pub fn ray(&self, from: V3, dir: V3, passed: impl Fn(Option<usize>) -> bool) -> Option<(f32, Option<usize>)> {
        let (from, dir) = (self.pose.local(from), self.pose.unturn(dir));
        let body = (!passed(None)).then(|| self.hull().hit(from, dir)).flatten().map(|d| (d, None));
        let panes = self.def.panes.iter().enumerate()
            .filter(|(i, _)| !self.broken[*i] && !passed(Some(*i)))
            .filter_map(|(i, (_, hull))| Some((hull.hit(from, dir)?, Some(i))));
        body.into_iter().chain(panes).min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Whether a man's body at `feet` stands in it
    fn overlaps(&self, at: V3, feet: V3) -> bool {
        let pose = Pose { at, ..self.pose };
        let l = pose.local(feet);
        self.hull().footprint().holds([l[0], l[2]], ACTOR_RADIUS) && l[1] < self.hull().max[1] && l[1] + crate::door::ACTOR_HEIGHT > self.hull().min[1]
    }

    /// Whether `feet` is within the angle ahead of it that its model's width and length give
    fn ahead(&self, feet: V3) -> bool {
        let h = self.hull();
        let front = (h.max[0] - h.min[0]).atan2(h.max[2] - h.min[2]);
        vehicle::bearing(self.pose.at, self.pose.yaw, feet).abs() <= front
    }

    /// Whether the floor footprints of this vehicle at `at` and `other` cross
    fn meets(&self, at: V3, other: &Car) -> bool {
        let corners = |c: &Car, at: V3| {
            let h = c.hull();
            let pose = Pose { at, ..c.pose };
            [[h.min[0], h.min[2]], [h.max[0], h.min[2]], [h.max[0], h.max[2]], [h.min[0], h.max[2]]].map(|p| pose.world([p[0], 0.0, p[1]]))
        };
        let (a, b) = (corners(self, at), corners(other, other.pose.at));
        // Two boxes are apart where a side of one has all of the other beyond it
        [a, b].iter().all(|c| {
            (0..2).all(|k| {
                let axis = [c[k + 1][0] - c[k][0], c[k + 1][2] - c[k][2]];
                let span = |c: &[V3; 4]| c.iter().map(|p| p[0] * axis[0] + p[2] * axis[1]).fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
                let (p, q) = (span(&a), span(&b));
                p.0 < q.1 && q.0 < p.1
            })
        })
    }
}

/// A man a vehicle may meet
#[derive(Clone, Copy)]
enum Man {
    Player(usize),
    Npc(usize),
}

impl Sim {
    /// Puts the vehicles of the mission file at `mission` into play, from each one's own file and
    /// model. Nothing with the rule off.
    pub fn load_vehicles(&mut self, mission: &Path) {
        if !self.vehicle_rule {
            return;
        }
        let records = crate::mission::layout(mission).vehicles;
        if records.iter().all(|v| !v.drive.car) {
            return;
        }
        let textures = crate::cxp::TextureProperties::load_or_warn();
        for record in records.into_iter().filter(|v| v.drive.car) {
            match read_def(record, &textures) {
                Ok(def) => self.add_vehicle(def),
                Err(e) => eprintln!("vehicle left out: {e:#}"),
            }
        }
    }

    /// Turns the rule on or off; off, there are no vehicles. A game says it before every tick: said again as it is, it
    /// changes nothing, and a team woken stays awake.
    pub fn set_vehicle_rule(&mut self, on: bool) {
        if on == self.vehicle_rule {
            return;
        }
        self.vehicle_rule = on;
        if !on {
            self.cars.clear();
            self.world.blockers.clear();
        }
        self.sleep_teams();
    }

    /// Every team that starts inactive sleeps (again), with the rule on; off, every man is in play
    pub(super) fn sleep_teams(&mut self) {
        for n in &mut self.npcs {
            n.inactive = self.vehicle_rule && n.team_off.is_some();
            (n.woken, n.woken_at) = (false, 0.0);
        }
    }

    /// Turns on what breaks a vehicle: engines, wheels, blasts (`Rules::vehicle_damage`)
    pub fn set_vehicle_damage_rule(&mut self, on: bool) {
        self.vehicle_damage_rule = on;
    }

    /// Wakes every inactive team named `name`, for the plan step of character `by`
    pub(crate) fn activate_team(&mut self, name: &str, by: usize) {
        let mut woke = false;
        for i in 0..self.npcs.len() {
            let n = &self.npcs[i];
            if !n.inactive || n.health.is_dead() || n.team_off.as_deref() != Some(name) {
                continue;
            }
            self.wake_man(i);
            woke = true;
        }
        if woke {
            self.say_team_woken(name, by);
        }
    }

    /// Brings man `i`, not yet in the world, into play: healthy and standing, at the start of his own plan
    pub(super) fn wake_man(&mut self, i: usize) {
        let (missed_alarm, now) = (self.tally.alarm, self.time);
        let n = &mut self.npcs[i];
        (n.inactive, n.woken) = (false, true);
        n.woken_at = now;
        n.health = combat::Health::with_limit(u32::from(n.health.limit));
        n.stance = Some(crate::mission::Stance::Stand);
        n.stunned_until = 0.0;
        if let Some(mind) = n.mind.as_mut() {
            mind.missed_alarm = missed_alarm;
        }
    }

    /// The vehicle's face a step of `max` along unit `dir` from `from` strikes first: how far, and its normal
    pub(super) fn vehicle_face_hit(&self, from: V3, dir: V3, max: f32) -> Option<(f32, V3)> {
        self.cars.iter().flat_map(|c| {
            let (at, way) = (c.pose.local(from), c.pose.unturn(dir));
            // The faces a bullet's ray meets: the body's and those of the panes not yet broken
            let panes = c.def.panes.iter().zip(&c.broken).filter(|(_, broken)| !**broken).flat_map(|((_, hull), _)| &hull.faces);
            c.hull().faces.iter().chain(panes).filter_map(move |f| Some((f.hit(at, way)?, c.pose.turn(f.normal))))
        }).filter(|h| h.0 <= max).min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// How far from `a` toward `b` a vehicle's box stops sight, if one does. A man seated in it is seen in it.
    pub(super) fn vehicle_hides(&self, a: V3, b: V3) -> Option<f32> {
        let sits_there = |c: &Car| c.seats.iter().flatten().any(|&m| {
            let p = self.npcs[m].pos;
            (p[0] - b[0]).hypot(p[2] - b[2]) <= ACTOR_RADIUS && (p[1] - b[1]).abs() <= crate::door::ACTOR_HEIGHT
        });
        let part = self.cars.iter().filter(|c| !sits_there(c)).filter_map(|c| c.blocker().met(a, b)).min_by(f32::total_cmp)?;
        Some(part * crate::sim::dist3(a, b))
    }

    /// Whether a man at `p` who has run into vehicle `car` is told to walk into it: he drops such a point
    pub(super) fn in_vehicle(&self, car: usize, p: V3) -> bool {
        self.world.blockers.get(car).is_some_and(|b| b.holds(p, ACTOR_RADIUS))
    }

    /// Stands a vehicle at its record's place, on the floor there
    pub fn add_vehicle(&mut self, def: Def) {
        let passengers = def.record.drive.passengers.iter().filter_map(|name| self.npcs.iter().position(|n| n.name.eq_ignore_ascii_case(name))).collect();
        let mut car = Car::new(Rc::new(def), passengers);
        self.settle_vehicle(&mut car);
        car.start = car.pose;
        self.cars.push(car);
        self.block_walkers();
    }

    /// The vehicles stand in the way of whoever walks
    pub(super) fn block_walkers(&mut self) {
        self.world.blockers = self.cars.iter().map(Car::blocker).collect();
    }

    /// Onto the floor under it, tilted to it
    fn settle_vehicle(&mut self, car: &mut Car) {
        let at = car.pose.at;
        let own = self.body_rooms.then(|| Sim::rooms_of_body(&self.visibility, &self.level, &self.world, self.sht.as_ref(), self.culling, at, &mut car.rooms));
        let before = own.map(|rooms| Sim::enter_rooms(&mut self.world, &mut self.applied_rooms, rooms));
        let from = [at[0], at[1] + FLOOR_FROM, at[2]];
        if let Some(hit) = self.world.level_raycast(from, [0.0, -1.0, 0.0], 100000.0) {
            car.pose.at[1] = from[1] - hit.dist;
            car.pose.up = hit.normal;
        }
        if let Some(before) = before {
            Sim::leave_rooms(&mut self.world, &mut self.applied_rooms, before);
        }
    }

    /// Whether a wall stands between `car` as it is and where its front would be with it at `to`
    fn walled(&mut self, car: &mut Car, to: V3) -> bool {
        let h = car.hull();
        let (half_width, half_length) = ((h.max[0] - h.min[0]) / 2.0, (h.max[2] - h.min[2]) / 2.0);
        let ahead = vehicle::forward(car.pose.yaw);
        let reach = half_length - half_width;
        let probe = [to[0] + ahead[0] * reach, to[1], to[2] + ahead[2] * reach];
        let own = self.body_rooms.then(|| Sim::rooms_of_body(&self.visibility, &self.level, &self.world, self.sht.as_ref(), self.culling, car.pose.at, &mut car.rooms));
        let before = own.map(|rooms| Sim::enter_rooms(&mut self.world, &mut self.applied_rooms, rooms));
        let clear = self.world.clear_body_sweep(car.pose.at, probe, half_width);
        if let Some(before) = before {
            Sim::leave_rooms(&mut self.world, &mut self.applied_rooms, before);
        }
        !clear
    }

    fn man_down(&self, npc: usize) -> bool {
        self.npcs.get(npc).is_none_or(|n| n.health.is_dead())
    }

    fn driver_down(&self, car: &Car) -> bool {
        car.seats.first().copied().flatten().is_some_and(|d| self.man_down(d))
    }

    /// Why it can drive no more, if it cannot
    fn disabled(&self, car: &Car) -> Option<Why> {
        let front_burst = car.burst.len() >= 2 && car.burst[0] && car.burst[1];
        [(self.driver_down(car), Why::DriverDown), (car.engine_dead(), Why::EngineDead), (front_burst, Why::Tires), (car.destroyed, Why::Destroyed)]
            .into_iter().find_map(|(is, why)| is.then_some(why))
    }

    fn car_sound(name: &str, at: V3, by: Option<SoundBy>) -> Event {
        Event::Sound { name: name.to_string(), at: Some(at), gain: 1.0, by }
    }

    /// The men on foot and up, with their feet: the players' and the characters
    fn men_afoot(&self) -> Vec<(Man, V3)> {
        let players = self.players.iter().enumerate()
            .filter(|(_, p)| p.active && p.respawn_at.is_none())
            .map(|(i, p)| (Man::Player(i), p.player.pos));
        let npcs = self.npcs.iter().enumerate()
            .filter(|(_, n)| !n.seated && !n.removed && n.in_play() && !n.health.is_dead())
            .map(|(i, n)| (Man::Npc(i), [n.pos[0], n.floor, n.pos[2]]));
        players.chain(npcs).collect()
    }

    fn note_vehicle(&mut self, car: usize, what: &'static str, man: Option<usize>, why: &'static str, step: usize, ev: &mut Vec<Event>) {
        let t = self.time;
        let name = self.cars.get(car).map_or_else(String::new, |c| c.name().to_string());
        ev.push(Event::Log(format!("t={t:.2} vehicle {name}: {what}{}{}", man.map_or(String::new(), |m| format!(" character {m}")), if why.is_empty() { String::new() } else { format!(" ({why})") })));
        self.tell_vehicle(t, name, what, man, why, step);
    }

    /// The vehicles' brains as they come due, and a tick of their driving
    pub(super) fn vehicles_tick(&mut self, dt: f32, ev: &mut Vec<Event>) {
        if self.cars.is_empty() {
            return;
        }
        for i in 0..self.cars.len() {
            if self.time + 1e-4 >= self.cars[i].next_think {
                self.cars[i].next_think = self.time + THINK;
                self.think_vehicle(i, ev);
            }
            self.drive_vehicle(i, dt, ev);
            self.hold_riders(i);
            self.lean_on_horn(i);
        }
        self.block_walkers();
    }

    /// A man has been killed, struck from `from`: a driver killed from ahead or behind falls on the horn
    pub(super) fn driver_killed(&mut self, npc: usize, from: combat::Facing) {
        if matches!(from, combat::Facing::Front | combat::Facing::Back) {
            for car in self.cars.iter_mut().filter(|c| c.seats.first() == Some(&Some(npc))) {
                car.horn_due = true;
            }
        }
    }

    /// The horn sounds once the driver who is to fall on it is down
    fn lean_on_horn(&mut self, i: usize) {
        let car = &self.cars[i];
        if car.horn || !car.horn_due || !self.driver_down(car) {
            return;
        }
        let down = car.seats[0].and_then(|d| self.npcs.get(d)).is_none_or(|n| match n.health.state {
            combat::NpcState::Dead { motion, start } => self.characters.as_ref().and_then(|c| c.frames_of(motion))
                .is_none_or(|frames| self.time >= start + super::characters::fall_after(n, frames - 1.0, self.fall_clock())),
            _ => true,
        });
        self.cars[i].horn = down;
    }

    fn think_vehicle(&mut self, i: usize, ev: &mut Vec<Event>) {
        if let Some(why) = self.disabled(&self.cars[i]).filter(|_| !matches!(self.cars[i].state, State::Braking(_) | State::Stopped(_))) {
            self.cars[i].state = State::Braking(why);
            self.cars[i].waiting = false;
            let step = self.cars[i].step;
            self.note_vehicle(i, "braking", None, why.name(), step, ev);
            return;
        }
        match self.cars[i].state {
            State::Boarding => self.board_vehicle(i, ev),
            State::Driving => self.steer_vehicle(i, ev),
            _ => {}
        }
    }

    fn board_vehicle(&mut self, i: usize, ev: &mut Vec<Event>) {
        let passengers = self.cars[i].passengers.clone();
        let mut down = 0;
        for &p in &passengers {
            if self.man_down(p) {
                down += 1;
                continue;
            }
            let n = &self.npcs[p];
            // A hostage a Rainbow team leads stays with it
            let led = self.rules.as_ref().is_some_and(|r| r.hostages.iter().any(|h| h.npc == p && matches!(h.care, super::rules::Care::Following(_))));
            // One of a team not yet woken stays where he is
            if n.seated || led || !n.in_play() {
                continue;
            }
            let car = &self.cars[i];
            let feet = [n.pos[0], n.floor, n.pos[2]];
            let near = car.def.spec.seats.iter().any(|s| super::dist3(car.pose.world(s.exit), feet) <= car.def.spec.activation);
            let Some(seat) = car.seats.iter().position(Option::is_none).filter(|_| near) else { continue };
            self.cars[i].seats[seat] = Some(p);
            let n = &mut self.npcs[p];
            n.seated = true;
            (n.walking, n.aiming, n.reload, n.gesture) = (false, false, None, None);
            if let Some(mind) = n.mind.as_mut() {
                mind.path.clear();
                mind.target = None;
            }
            self.note_vehicle(i, "boarded", Some(p), "", 0, ev);
        }
        let car = &mut self.cars[i];
        let aboard = car.seats.iter().flatten().count();
        if aboard > 0 && aboard + down >= passengers.len() {
            car.delay -= THINK;
            if car.delay <= 0.0 {
                car.state = State::Driving;
                self.squeal(i, ev);
                self.note_vehicle(i, "started", None, "", 0, ev);
                self.steer_vehicle(i, ev);
            }
        }
    }

    /// The tires of a vehicle with wheels as it sets off, one that does not mind men
    fn squeal(&self, i: usize, ev: &mut Vec<Event>) {
        let car = &self.cars[i];
        if !car.def.spec.wheels.is_empty() && !car.def.record.drive.avoids_humans {
            ev.push(Self::car_sound("a_squeal.wav", car.pose.at, None));
        }
    }

    fn steer_vehicle(&mut self, i: usize, ev: &mut Vec<Event>) {
        let waiting = self.cars[i].def.record.drive.avoids_humans && {
            let car = &self.cars[i];
            let h = car.hull();
            let radius = (h.max[0] - h.min[0]).hypot(h.max[2] - h.min[2]) / 2.0;
            self.men_afoot().iter().any(|&(_, feet)| car.ahead(feet) && (feet[0] - car.pose.at[0]).hypot(feet[2] - car.pose.at[2]) <= radius)
        };
        let def = self.cars[i].def.clone();
        self.cars[i].waiting = waiting;
        self.cars[i].idle = false;
        // It brakes where it is, its wheels straight
        if waiting {
            return;
        }
        loop {
            let car = &mut self.cars[i];
            let step = car.step;
            match def.record.drive.steps.get(step) {
                Some(CarStep::ChangeSpeed(v)) => {
                    car.throttle = *v;
                    car.step += 1;
                    self.note_vehicle(i, "step", None, "change_speed", step, ev);
                }
                Some(CarStep::PatrolPath(points)) => {
                    // The first path is the one it starts on
                    if car.path.replace(step).is_some_and(|p| p != step) {
                        self.squeal(i, ev);
                    }
                    let car = &mut self.cars[i];
                    match vehicle::look_ahead(car.pose.at, points, &mut car.waypoint, LOOK_AHEAD) {
                        Some(to) => car.pose.yaw += vehicle::bearing(car.pose.at, car.pose.yaw, to).clamp(-MOST_TURN, MOST_TURN),
                        None => {
                            car.step += 1;
                            car.waypoint = 0;
                            car.idle = true;
                            car.next_think = self.time + PATH_END;
                            self.note_vehicle(i, "step", None, "path_end", step, ev);
                            // On to the next step in the same think
                            continue;
                        }
                    }
                    return;
                }
                None => {
                    car.state = State::Braking(Why::RouteOver);
                    self.note_vehicle(i, "braking", None, Why::RouteOver.name(), step, ev);
                    return;
                }
            }
        }
    }

    fn drive_vehicle(&mut self, i: usize, dt: f32, ev: &mut Vec<Event>) {
        let mut car = self.cars[i].clone();
        let why = match car.state {
            State::Driving if !car.idle => None,
            State::Braking(why) => Some(why),
            _ => return,
        };
        let spec = &car.def.spec;
        if why.is_none() && !car.waiting && car.throttle > 0.0 {
            // Up by the acceleration, and a lower speed is taken at once
            car.speed = (car.speed + spec.acceleration * dt).min(car.throttle);
        } else {
            let half = if self.driver_down(&car) { 0.5 } else { 1.0 };
            car.speed = (car.speed - spec.deceleration * half * dt).max(0.0);
        }
        if car.speed > 0.0 {
            car.wheel = (car.wheel + dt * car.speed * WHEEL_TURN) % std::f32::consts::TAU;
            self.move_vehicle(i, &mut car, dt, ev);
        }
        let stopped = why.filter(|_| car.speed == 0.0);
        if let Some(why) = stopped {
            car.state = State::Stopped(why);
            // Its brakes, under a driver who lives
            if !car.def.spec.wheels.is_empty() && car.seats.first().copied().flatten().is_some() && !self.driver_down(&car) {
                ev.push(Self::car_sound("a_vcrbr.wav", car.pose.at, None));
            }
        }
        self.cars[i] = car;
        if let Some(why) = stopped {
            let step = self.cars[i].step;
            self.note_vehicle(i, "stopped", None, why.name(), step, ev);
            self.hold_riders(i);
            self.get_out(i, ev);
        }
    }

    fn move_vehicle(&mut self, i: usize, car: &mut Car, dt: f32, ev: &mut Vec<Event>) {
        let ahead = vehicle::forward(car.pose.yaw);
        let step = [ahead[0] * car.speed * dt, 0.0, ahead[2] * car.speed * dt];
        let at = car.pose.at;
        let mut to = [at[0] + step[0], at[1], at[2] + step[2]];
        // A wall, or another vehicle, and it stays where it was
        if self.walled(car, to) || self.cars.iter().enumerate().any(|(k, o)| k != i && car.meets(to, o)) {
            to = at;
        }
        for (man, feet) in self.men_afoot() {
            let own = matches!(man, Man::Npc(n) if car.passengers.contains(&n));
            if own || !car.overlaps(to, feet) || !car.ahead(feet) {
                continue;
            }
            let pushed = [feet[0] + step[0] * PUSH, feet[1], feet[2] + step[2] * PUSH];
            let lift = |me: &mut V3| (me[0], me[2]) = (pushed[0], pushed[2]);
            // Not into a wall
            if self.world.wall_clearance(&crate::collision::Player::new(pushed)) >= 0.0 {
                match man {
                    Man::Player(s) => lift(&mut self.players[s].player.pos),
                    Man::Npc(n) => lift(&mut self.npcs[n].pos),
                }
            }
            let (who, number, why) = match man {
                Man::Player(s) => ((true, s), None, "player"),
                Man::Npc(n) => ((false, n), Some(n), ""),
            };
            if !car.pushed.contains(&who) {
                car.pushed.push(who);
                self.note_vehicle(i, "man_pushed", number, why, car.step, ev);
            }
            if car.speed >= RUN_OVER {
                self.run_over(i, man, car, ev);
            }
        }
        car.pose.at = to;
        self.settle_vehicle(car);
    }

    fn run_over(&mut self, i: usize, man: Man, car: &Car, ev: &mut Vec<Event>) {
        let dir = vehicle::forward(car.pose.yaw);
        match man {
            Man::Player(s) => {
                let from = self.placement(s).facing_of_shot(dir);
                let at = self.players[s].player.pos;
                let all = self.players[s].hp;
                self.hurt_player_by(s, None, all, at, Wound::Blast(from), None, Cause::Vehicle, None, ev);
                let step = car.step;
                if self.players[s].respawn_at.is_some() {
                    self.note_vehicle(i, "man_killed", None, "player", step, ev);
                }
            }
            Man::Npc(n) => {
                if self.spared_by_hostage_god(n) {
                    return;
                }
                let npc = &self.npcs[n];
                let placement = combat::Placement { pos: npc.pos, yaw_deg: npc.yaw, scale: npc.scale };
                let from = placement.facing_of_shot(dir);
                let how = self.dying_posture(n);
                let all = self.npcs[n].health.hp;
                if matches!(self.npcs[n].health.apply_blast(all, from, self.time, how), combat::HitResult::Killed) {
                    self.npcs[n].felled_by_enemy |= self.mission_verdicts;
                    self.fell(n, from);
                    let step = car.step;
                    self.note_vehicle(i, "man_killed", Some(n), "", step, ev);
                }
            }
        }
    }

    /// Those aboard stay in their seats, turned with it
    pub(crate) fn hold_riders(&mut self, i: usize) {
        let car = &self.cars[i];
        for (seat, man) in car.seats.iter().enumerate() {
            let Some(n) = man.and_then(|m| self.npcs.get_mut(m)) else { continue };
            let at = car.pose.world(car.def.spec.seats[seat].at);
            let lift = n.pos[1] - n.floor;
            n.seated = true;
            n.pos = [at[0], at[1] + lift, at[2]];
            n.floor = at[1];
            n.yaw = car.pose.yaw.to_degrees();
        }
    }

    /// The living get out at their seat's exit, or at another's when theirs has no room
    fn get_out(&mut self, i: usize, ev: &mut Vec<Event>) {
        for seat in 0..self.cars[i].seats.len() {
            let Some(m) = self.cars[i].seats[seat].filter(|&m| !self.man_down(m)) else { continue };
            let car = &self.cars[i];
            let exits: Vec<V3> = std::iter::once(seat).chain((0..car.seats.len()).filter(|&k| k != seat)).map(|k| car.pose.world(car.def.spec.seats[k].exit)).collect();
            let taken: Vec<V3> = self.men_afoot().into_iter().map(|(_, f)| f).collect();
            let Some(exit) = exits.into_iter().find_map(|at| {
                let floor = self.world.ground_at(at[0], at[2], at[1] + FLOOR_FROM)?;
                let feet = [at[0], floor, at[2]];
                let free = taken.iter().all(|o| (o[0] - at[0]).hypot(o[2] - at[2]) >= 2.0 * ACTOR_RADIUS);
                (free && self.world.wall_clearance(&crate::collision::Player::new(feet)) >= 0.0).then_some(feet)
            }) else {
                continue;
            };
            self.cars[i].seats[seat] = None;
            let n = &mut self.npcs[m];
            let lift = n.pos[1] - n.floor;
            n.seated = false;
            n.pos = [exit[0], exit[1] + lift, exit[2]];
            n.floor = exit[1];
            n.walk_rooms = Default::default();
            // A leader's plan is over, and he looks for cover
            if let Some(mind) = n.mind.as_mut().filter(|m| m.member == 0) {
                mind.drop_plan();
                mind.seek_cover(exit);
            }
            self.note_vehicle(i, "passenger_out", Some(m), "", 0, ev);
        }
    }

    /// The nearest vehicle face or pane a bullet from `eye` along `dir` strikes, other than those
    /// it has gone through: which vehicle, how far, and the pane if it is one
    pub(super) fn vehicle_hit(&self, eye: V3, dir: V3, passed: &[(usize, Option<usize>)]) -> Option<(usize, f32, Option<usize>)> {
        self.cars.iter().enumerate()
            .filter_map(|(i, c)| c.ray(eye, dir, |pane| passed.contains(&(i, pane))).map(|(d, pane)| (i, d, pane)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// What a bullet of `ammo` that has flown `flown` has left after passing something of this
    /// resistance, and None if that stops it
    fn through_resistance(&self, ammo: Option<&(String, bool)>, energy: Option<f32>, flown: f32, resistance: f32) -> Option<f32> {
        let gunfire = self.gunfire.as_ref()?;
        let (name, suppressed) = ammo?;
        let ammo = gunfire.ammo(name, *suppressed)?;
        let there = gunfire.held_energy(ammo, energy.unwrap_or(ammo.kill_energy), flown / 100.0);
        crate::door::pierces(there, resistance, ammo.penetration)
    }

    /// The energy a bullet keeps through a vehicle's body, or None if the body stops it
    pub(super) fn pierce_vehicle(&self, car: usize, ammo: Option<&(String, bool)>, energy: Option<f32>, flown: f32) -> Option<f32> {
        let resistance = self.cars[car].def.spec.armor * BODY_RESISTANCE;
        self.through_resistance(ammo, energy, flown, resistance)
    }

    /// Whether character `npc` sits in a vehicle whose body, on the line from `eye` to `aim`, stops the rounds of the man in
    /// `slot` and is not harmed by them
    pub(crate) fn behind_armor(&self, slot: usize, npc: usize, eye: V3, aim: V3) -> bool {
        let Some(car) = self.cars.iter().position(|c| self.npcs[npc].seated && c.seats.contains(&Some(npc))) else { return false };
        let away = super::dist3(eye, aim);
        let dir: V3 = std::array::from_fn(|k| (aim[k] - eye[k]) / away.max(1e-3));
        let Some((d, _)) = self.cars[car].ray(eye, dir, |pane| pane.is_some()).filter(|&(d, _)| d < away) else { return false };
        let round = self.round_of(slot);
        let there = self.gunfire.as_ref().and_then(|g| g.ammo(&round.0, round.1).map(|a| g.held_energy(a, a.kill_energy, d / 100.0)));
        there.is_some_and(|there| there < self.cars[car].def.spec.armor) && self.pierce_vehicle(car, Some(&round), None, d).is_none()
    }

    /// A bullet of `ammo` on a face of vehicle `i`, `d` along its line: the hit is heard, and what breaks the vehicle
    /// is tried, its fuel, or its engines and wheels behind that line
    #[allow(clippy::too_many_arguments)]
    pub(super) fn strike_vehicle_body(&mut self, i: usize, eye: V3, dir: V3, d: f32, ammo: Option<&(String, bool)>, energy: Option<f32>, flown: f32, by: Shooter, ev: &mut Vec<Event>) {
        let at: V3 = std::array::from_fn(|k| eye[k] + dir[k] * d);
        let car = &self.cars[i];
        ev.push(Event::HitSound { name: car.def.spec.hit_sound.clone(), at, by: Some(by.into()), time: self.time });
        if !self.vehicle_damage_rule {
            return;
        }
        let Some(gunfire) = self.gunfire.as_ref() else { return };
        let Some(ammo) = ammo.and_then(|(name, suppressed)| gunfire.ammo(name, *suppressed)) else { return };
        let (start, meters) = (energy.unwrap_or(ammo.kill_energy), flown / 100.0);
        let there = gunfire.held_energy(ammo, start, meters);
        let damage = gunfire.thing_damage(ammo, start, meters) as i32;
        let (from, way) = (car.pose.local(eye), car.pose.unturn(dir));
        if car.hull().face_hit(from, way).is_some_and(|(_, f)| f.explodes) {
            if there >= car.def.spec.armor && !car.destroyed {
                self.cars[i].destroyed = true;
                self.block_walkers();
                let (who, side) = match by {
                    Shooter::Player(s) => (self.occupant(s), self.players[s].side),
                    Shooter::Character(_) => (Occupant { slot: usize::MAX, joined: 0 }, None),
                };
                if self.objective_objects {
                    self.explode_fuel(i, at, who, side, ev);
                } else {
                    self.blast(at, who, side, FUEL_BLAST, None, None, ev);
                }
            }
            return;
        }
        // An engine's box takes the place of the face, wherever it lies; a wheel's counts only when no farther
        let mut reach = d;
        let mut engine = None;
        for (k, &corners) in car.def.spec.engines.iter().enumerate() {
            if let Some(t) = ray_box(from, way, corners) {
                (reach, engine) = (t, Some(k));
            }
        }
        let mut wheel = None;
        for (k, hull) in car.def.wheels.iter().enumerate() {
            if let Some(t) = ray_box(from, way, (hull.min, hull.max)).filter(|&t| t <= reach) {
                (reach, wheel) = (t, Some(k));
            }
        }
        if let Some(k) = wheel {
            if there > car.def.spec.tire_armor {
                self.burst(i, k, ev);
            }
        } else if let Some(k) = engine {
            if there >= car.def.spec.armor && car.engines[k] > 0 {
                let car = &mut self.cars[i];
                car.engines[k] -= damage;
            }
        }
    }

    /// Each vehicle whose engine is dead, for its smoke: its number, the middle of the engine's box as the vehicle
    /// stands, and the way the vehicle faces
    pub fn dead_engines(&self) -> Vec<(usize, V3, V3)> {
        self.cars.iter().enumerate().flat_map(|(i, car)| {
            car.def.spec.engines.iter().zip(&car.engines).find(|(_, hp)| **hp < 1).map(|((a, b), _)| {
                (i, car.pose.world(std::array::from_fn(|k| (a[k] + b[k]) * 0.5)), car.pose.turn([0.0, 0.0, 1.0]))
            })
        }).collect()
    }

    /// The explosion of the fuel of vehicle `i` struck at `at`, by the size of the fuel's box, and its pieces, which
    /// start about that box's middle and fly away from it
    fn explode_fuel(&mut self, i: usize, at: V3, who: Occupant, side: Option<Side>, ev: &mut Vec<Event>) {
        // The struck model's: a wreck may have no fuel faces
        let car = &self.cars[i];
        let Some((lo, hi)) = car.def.hull.fuel_box else {
            self.blast(at, who, side, FUEL_BLAST, None, None, ev);
            return;
        };
        let big = (0..3).map(|k| hi[k] - lo[k]).product::<f32>() > FUEL_BIG;
        let (record, size) = if big { (FUEL_BLAST, FUEL_BIG_SIZE) } else { FUEL_SMALL };
        let middle = car.pose.world(std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5));
        let first = ev.len();
        self.blast(at, who, side, record, None, None, ev);
        if let Some(Event::Blast { scale, .. }) = ev[first..].iter_mut().find(|e| matches!(e, Event::Blast { .. })) {
            *scale = size;
        }
        let damage = self.ecm.explosion(record).map_or(0, |class| self.ecm.non_human_damage(class.zone_at(middle, None, middle).0, 0.0));
        next_rng(&mut self.rng);
        let start = |rng: &mut u64| {
            let off = [
                crate::debris::between(rng, -FUEL_PIECE_AWAY, FUEL_PIECE_AWAY),
                crate::debris::between(rng, 0.0, FUEL_PIECE_UP),
                crate::debris::between(rng, -FUEL_PIECE_AWAY, FUEL_PIECE_AWAY),
            ];
            std::array::from_fn(|k| middle[k] + off[k])
        };
        let has_model = |name: &str| crate::util::find_named(std::path::Path::new("data/model"), name).is_some();
        let models = FUEL_PIECES.map(String::from);
        let pieces = crate::debris::scattered(&models, (FUEL_PIECE_SIZE, FUEL_PIECE_SIZE), start, middle, damage, self.debris_count, self.rng, |_| true, has_model);
        self.debris.extend(pieces);
    }

    fn burst(&mut self, i: usize, wheel: usize, ev: &mut Vec<Event>) {
        let car = &mut self.cars[i];
        if car.burst.get(wheel) == Some(&false) {
            car.burst[wheel] = true;
            ev.push(Self::car_sound("c_tire.wav", car.pose.at, None));
        }
    }

    /// A blast of the class `record` at `c` destroys each vehicle whose middle is within its kill range with nothing
    /// between, and bursts the tires on the side it came from
    pub(super) fn blast_vehicles(&mut self, c: V3, room: Option<u32>, record: &str, axis: Option<V3>, ev: &mut Vec<Event>) {
        if !self.vehicle_damage_rule || self.cars.is_empty() {
            return;
        }
        let Some(class) = self.ecm.explosion(record).cloned() else { return };
        let faces = axis.filter(|_| self.blast_rules && class.back.is_some());
        for i in 0..self.cars.len() {
            let car = &self.cars[i];
            let h = car.hull();
            let middle: V3 = std::array::from_fn(|k| (h.min[k] + h.max[k]) / 2.0);
            let centre = car.pose.world(middle);
            let (zone, _) = self.blast_judged(&class, c, faces, centre);
            let mut reach = zone.kill_range;
            if class.blast_radius > 0.0 {
                reach = reach.min(class.blast_radius);
            }
            if super::dist3(c, centre) >= reach * crate::grenade::UNITS_PER_METER || !self.blast_clear(room, c, centre) {
                continue;
            }
            // Within the angle its width and length give it came from ahead or from behind, else from a side
            let from = car.pose.local(c);
            let (from_x, from_z) = (from[0] - middle[0], from[2] - middle[2]);
            let angle = from_x.atan2(from_z).abs();
            let front = (h.max[0] - h.min[0]).atan2(h.max[2] - h.min[2]);
            let near: Vec<usize> = car.def.wheels.iter().enumerate().filter_map(|(k, w)| {
                let (x, z) = ((w.min[0] + w.max[0]) / 2.0 - middle[0], (w.min[2] + w.max[2]) / 2.0 - middle[2]);
                let is = if angle <= front { z > 0.0 } else if angle >= std::f32::consts::PI - front { z < 0.0 } else { x * from_x > 0.0 };
                is.then_some(k)
            }).collect();
            self.cars[i].destroyed = true;
            for k in near {
                self.burst(i, k, ev);
            }
        }
        self.block_walkers();
    }

    /// A bullet on a vehicle's pane, an ordinary pane of glass: whether it breaks, and what the
    /// bullet has left. Without the rule for kinds of glass it breaks at once.
    pub(super) fn strike_vehicle_pane(&mut self, car: usize, pane: usize, ammo: Option<&(String, bool)>, energy: Option<f32>, flown: f32) -> (bool, Option<f32>) {
        let kind = self.cars[car].def.panes[pane].0;
        let damage = self.gunfire.as_ref().filter(|_| self.pane_bullets).zip(ammo).and_then(|(g, (name, suppressed))| {
            let ammo = g.ammo(name, *suppressed)?;
            Some(g.thing_damage(ammo, energy.unwrap_or(ammo.kill_energy), flown / 100.0))
        });
        let left = self.through_resistance(ammo, energy, flown, kind.resistance());
        let c = &mut self.cars[car];
        let breaks = damage.is_none_or(|damage| {
            c.hits[pane] += crate::glass::strike_count(damage);
            kind.bullet_breaks(damage, c.hits[pane])
        });
        c.broken[pane] |= breaks;
        (breaks, left)
    }

    /// The sounds the vehicles keep up, on or off
    pub fn vehicle_loops(&self) -> Vec<CarLoop> {
        self.cars.iter().enumerate().flat_map(|(i, c)| {
            let spec = &c.def.spec;
            let horn = if spec.run_sound.eq_ignore_ascii_case(TRUCK_RUNS) { TRUCK_HORN } else { HORN };
            [
                CarLoop { car: i, horn: false, name: spec.run_sound.clone(), at: c.pose.at, on: matches!(c.state, State::Driving | State::Braking(_)), range: (spec.min_distance, spec.max_distance) },
                CarLoop { car: i, horn: true, name: horn.to_string(), at: c.pose.at, on: c.horn, range: HORN_RANGE },
            ]
        }).collect()
    }

    /// A line for each vehicle, for a dump
    pub fn vehicle_report(&self) -> Vec<String> {
        self.cars.iter().map(|c| {
            let p = c.pose.at;
            let seats: Vec<String> = c.seats.iter().map(|s| s.map_or("-".to_string(), |m| format!("n{m}"))).collect();
            format!("{}: at ({:.0}, {:.0}, {:.0}) heading {:.0}, speed {:.0}, {}{}, step {}, seats {}", c.name(), p[0], p[1], p[2], c.pose.yaw.to_degrees(), c.speed, c.state.name(), if c.waiting { " (waiting for a man)" } else { "" }, c.step(), seats.join(" "))
        }).collect()
    }

    pub(crate) fn vehicle_snaps(&self) -> Vec<CarSnap> {
        self.cars.iter().map(|c| CarSnap {
            at: c.pose.at,
            yaw: c.pose.yaw,
            up: c.pose.up,
            speed: c.speed,
            wheel: c.wheel,
            state: c.state.code(),
            waiting: c.waiting,
            seats: c.seats.iter().map(|s| s.map(|m| m as u16)).collect(),
            broken: c.broken.clone(),
            engine_dead: c.engine_dead(),
            destroyed: c.destroyed,
            horn: c.horn,
            burst: c.burst.clone(),
        }).collect()
    }

    /// Makes a client's copy of the vehicles, and who sits in them, match the server's
    pub(crate) fn apply_vehicle_snaps(&mut self, snaps: &[CarSnap]) {
        for n in &mut self.npcs {
            n.seated = false;
        }
        // Each man in one seat at most
        let mut aboard: Vec<usize> = Vec::new();
        for (i, s) in snaps.iter().enumerate().take(self.cars.len()) {
            let c = &mut self.cars[i];
            c.pose = Pose { at: s.at, yaw: s.yaw, up: s.up };
            (c.speed, c.wheel, c.waiting) = (s.speed, s.wheel, s.waiting);
            c.state = State::of_code(s.state).unwrap_or_default();
            c.seats.fill(None);
            for (k, &man) in s.seats.iter().enumerate().take(c.seats.len()) {
                let man = man.map(usize::from).filter(|&m| m < self.npcs.len() && !aboard.contains(&m));
                aboard.extend(man);
                c.seats[k] = man;
            }
            for (broken, &b) in c.broken.iter_mut().zip(&s.broken) {
                *broken = b;
            }
            c.engines.fill(if s.engine_dead { 0 } else { ENGINE_POINTS });
            (c.destroyed, c.horn) = (s.destroyed, s.horn);
            for (burst, &b) in c.burst.iter_mut().zip(&s.burst) {
                *burst = b;
            }
            self.hold_riders(i);
        }
        self.block_walkers();
    }

    /// The vehicles by name and place, for the conditions
    pub(super) fn vehicle_places(&self) -> impl Iterator<Item = (String, V3)> {
        self.cars.iter().map(|c| (c.name().to_ascii_lowercase(), c.pose.at))
    }
}

/// A walking man who has run into a vehicle drops the points of his way inside its box and goes
/// round by its corners. None if his way is left as it was; otherwise whether any of it is left.
pub(super) fn walk_round(blockers: &[Blocker], sht: Option<&crate::sht::Sht>, path: &mut Vec<(V3, Option<u32>)>, touched: Option<usize>, feet: V3) -> Option<bool> {
    let car = blockers.get(touched?)?;
    path.first()?;
    let inside = path.iter().take_while(|p| car.holds(p.0, ACTOR_RADIUS)).count();
    path.drain(..inside);
    let Some(&(next, _)) = path.first() else { return Some(false) };
    let corners = way_round(car, sht, feet, next);
    if corners.is_empty() {
        return (inside > 0).then_some(true);
    }
    path.splice(0..0, corners.into_iter().map(|c| (c, None)));
    Some(true)
}

/// The corner points that lead round the vehicle a man has run into, on his way from `feet` to `goal`
pub(super) fn corners_round(blockers: &[Blocker], sht: Option<&crate::sht::Sht>, touched: usize, feet: V3, goal: V3) -> Vec<V3> {
    blockers.get(touched).map_or_else(Vec::new, |car| way_round(car, sht, feet, goal))
}

/// How near a vehicle a man goes round it where there is no room farther out
const CLOSE_ROUND: f32 = ACTOR_RADIUS + 10.0;

/// The corner points round `car` from `feet` to `goal`: the near end's. Where a wall stands on the way to them, those of
/// the other end, and then those of either close by it (all off the walls), the first with no wall on the way
fn way_round(car: &Blocker, sht: Option<&crate::sht::Sht>, feet: V3, goal: V3) -> Vec<V3> {
    use super::sweep::{Sweep, push_out, sweep_with_radius};
    let way = car.detour(feet, goal, false, vehicle::CORNER_OUT);
    let Some(sht) = sht else { return way };
    let walks = |way: &[V3]| std::iter::once(&feet).chain(way).zip(way).all(|(&a, &b)| sweep_with_radius(sht, a, b, ACTOR_RADIUS) != Sweep::Blocked);
    if walks(&way) {
        return way;
    }
    let off = |p: V3| push_out(sht, p, p, ACTOR_RADIUS, crate::door::ACTOR_HEIGHT).map_or(p, |q| q.0);
    [(true, vehicle::CORNER_OUT), (false, CLOSE_ROUND), (true, CLOSE_ROUND)].into_iter()
        .map(|(other, by)| car.detour(feet, goal, other, by).into_iter().map(off).collect::<Vec<_>>())
        .find(|other| !other.is_empty() && walks(other)).unwrap_or(way)
}

/// A vehicle's own file and models
fn read_def(record: crate::mission::Vehicle, textures: &crate::cxp::TextureProperties) -> Result<Def> {
    let file = &record.drive.file;
    let path = crate::util::find_named(Path::new("data/actor"), file).with_context(|| format!("no vehicle file {file}"))?;
    let text = crate::gamedata::read(&path).with_context(|| format!("could not read {}", path.display()))?;
    let mut spec = vehicle::parse_vcl(&String::from_utf8_lossy(&text)).with_context(|| format!("{}", path.display()))?;
    let model = |name: &str| -> Result<Model> {
        let path = crate::util::find_named(Path::new("data/model"), name).with_context(|| format!("no model {name}"))?;
        map::read_model_grouped(&path)
    };
    let passes = |texture: &str| textures.get(texture).is_some_and(|p| p.gun_pass);
    let hull = Hull::of_model(&model(&spec.model)?, [0.0; 3], 0.0, passes);
    let panes = spec.glass.iter().map(|g| {
        let kind = *[Kind::Standard, Kind::Safety, Kind::BulletResistant, Kind::HeavyBulletResistant].get(g.kind as usize).context("no such kind of glass")?;
        Ok((kind, Hull::of_model(&model(&g.model)?, g.at, g.turn, passes)))
    }).collect::<Result<_>>()?;
    let wheels = spec.wheels.iter().map(|w| {
        let placed = Hull::of_model(&model(&w.model)?, w.at, w.turn, passes);
        Ok(Hull::of_box(placed.min, placed.max))
    }).collect::<Result<_>>()?;
    // The damaged model of most vehicles is not in the game: they keep their own
    let wreck = model(&spec.damaged).ok().map(|m| Hull::of_model(&m, [0.0; 3], 0.0, passes));
    // Drawn whole where the damaged one is not to be had
    if wreck.is_none() {
        spec.damaged = spec.model.clone();
    }
    for w in &mut spec.wheels {
        if model(&w.damaged).is_err() {
            w.damaged = w.model.clone();
        }
    }
    Ok(Def { record, spec, hull, panes, wheels, wreck })
}

#[cfg(test)]
pub(super) mod tests;
