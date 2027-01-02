//! The level's objects with records of their own, in play (`Sim::map_objects`): solid to men, to the walking test and
//! to rays by their records' words, and a bullet goes through one that cannot take its energy.

use super::*;
use crate::collision::{ObjectBody, ObjectFace, GONE};
use crate::gadget::Fall;
use crate::mapobject::{placed, toughness_class, MapObject, Matrix, Shape, UNBREAKABLE};

/// The points an object of each toughness class starts with: those left till it is destroyed, and till it breaks
pub(super) const POINTS: [(i32, i32); 5] = [(4, 2), (45, 30), (70, 60), (150, 100), (150, 100)];
/// The explosion an object's effect word sets off: the word, its `ecm.txt` record and the size it is drawn at
const EXPLOSIONS: [(&str, &str, f32); 3] = [("small explosion", "Small Spherical", 1.0), ("medium explosion", "Medium Spherical", 1.5), ("large explosion", "Large Spherical", 2.0)];
/// How far over an object's place its explosion goes off
const EXPLOSION_RISE: f32 = 2.0;

/// An object in play: whole, broken or gone, the points it has left, and the boxes of its models
#[derive(Clone, Copy, Debug, Default)]
pub struct ObjectState {
    pub stage: usize,
    pub destroy: i32,
    pub break_points: i32,
    pub bounds: [Option<(V3, V3)>; 2],
    /// How far down it has come from where its record puts it, the fall it is in, and the point of each of its
    /// models that comes to rest
    pub fallen: f32,
    pub fall: Option<Fall>,
    pub feet: [V3; 2],
}

impl ObjectState {
    /// A whole object of the toughness `word`
    pub(super) fn whole(word: &str, bounds: [Option<(V3, V3)>; 2]) -> ObjectState {
        let (destroy, break_points) = POINTS[toughness_class(word)];
        let feet = bounds.map(|b| b.map_or([0.0; 3], |(lo, hi)| [(lo[0] + hi[0]) * 0.5, lo[1], (lo[2] + hi[2]) * 0.5]));
        ObjectState { stage: 0, destroy, break_points, bounds, fallen: 0.0, fall: None, feet }
    }
}

/// The corners of the box `lo`..`hi` standing at `m` (bit 0 the far x, bit 1 the far y, bit 2 the far z)
fn corners(m: &Matrix, (lo, hi): (V3, V3)) -> [V3; 8] {
    std::array::from_fn(|k| placed(m, [if k & 1 != 0 { hi[0] } else { lo[0] }, if k & 2 != 0 { hi[1] } else { lo[1] }, if k & 4 != 0 { hi[2] } else { lo[2] }]))
}

/// A face from three corners, its normal turned away from `middle`
fn outward(corners: [V3; 3], middle: V3) -> Option<ObjectFace> {
    let [a, b, c] = corners;
    let (u, v): (V3, V3) = (std::array::from_fn(|k| b[k] - a[k]), std::array::from_fn(|k| c[k] - a[k]));
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let long = dist3(n, [0.0; 3]);
    if long <= 0.0 {
        return None;
    }
    let side = if (0..3).map(|k| n[k] * (a[k] - middle[k])).sum::<f32>() < 0.0 { -long } else { long };
    Some(ObjectFace { corners, normal: n.map(|x| x / side), material: usize::MAX })
}

/// The six sides of a box by its corners, each going round
const SIDES: [[usize; 4]; 6] = [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]];
/// The corners of its model's top, going round
const TOP: [usize; 4] = [2, 3, 7, 6];

fn box_faces(c: &[V3; 8]) -> Vec<ObjectFace> {
    let middle: V3 = std::array::from_fn(|k| c.iter().map(|p| p[k]).sum::<f32>() / c.len() as f32);
    SIDES.iter().flat_map(|s| [[c[s[0]], c[s[1]], c[s[2]]], [c[s[0]], c[s[2]], c[s[3]]]]).filter_map(|t| outward(t, middle)).collect()
}

/// The upright walls under the four top edges of the box with corners `c`, from `y` up to `y` and `height`
fn way_faces(c: &[V3; 8], y: f32, height: f32) -> Vec<ObjectFace> {
    let middle: V3 = std::array::from_fn(|k| TOP.iter().map(|&i| c[i][k]).sum::<f32>() / TOP.len() as f32);
    (0..TOP.len()).flat_map(|k| {
        let (p, q) = (c[TOP[k]], c[TOP[(k + 1) % TOP.len()]]);
        let (a, b, high_b, high_a) = ([p[0], y, p[2]], [q[0], y, q[2]], [q[0], y + height, q[2]], [p[0], y + height, p[2]]);
        let from = [middle[0], y, middle[2]];
        [outward([a, b, high_b], from), outward([a, high_b, high_a], from)]
    }).flatten().collect()
}

/// What the world holds of `o`, its model `model` with the box `bounds`
fn body(o: &MapObject, model: Option<&crate::map::Object>, bounds: Option<(V3, V3)>) -> ObjectBody {
    let mut body = ObjectBody {
        room: o.room,
        ray: Default::default(),
        one_sided: o.ray == Shape::Polygon,
        walk: [None, None],
        way: Vec::new(),
        shields: [&o.toughness, &o.broken_toughness].map(|word| toughness_class(word) == UNBREAKABLE),
    };
    let Some(bounds) = bounds else { return body };
    // Broken, it keeps the shapes of the whole one, where the broken one stands
    for (stage, m) in [Some(o.at), o.broken_at].into_iter().enumerate() {
        let Some(m) = m else { continue };
        let c = corners(&m, bounds);
        body.ray[stage] = match o.ray {
            Shape::Box => box_faces(&c),
            Shape::Polygon => model
                .map_or_else(Vec::new, |model| crate::level::model_faces(std::slice::from_ref(model), |_| false))
                .into_iter()
                .filter_map(|(t, n, material)| {
                    let t = t.map(|p| placed(&m, p));
                    // The normal by the turn and the sizes together: the face's own side is kept
                    let turned: V3 = std::array::from_fn(|k| m[k] * n[0] + m[4 + k] * n[1] + m[8 + k] * n[2]);
                    let long = dist3(turned, [0.0; 3]);
                    (long > 0.0).then(|| ObjectFace { corners: t, normal: turned.map(|x| x / long), material })
                })
                .collect(),
            Shape::Cylinder | Shape::None => Vec::new(),
        };
        body.walk[stage] = (o.walk == Shape::Box).then_some(c);
    }
    if o.walk == Shape::Box {
        let height = (bounds.1[1] - bounds.0[1]) * dist3([o.at[4], o.at[5], o.at[6]], [0.0; 3]);
        body.way = way_faces(&corners(&o.at, bounds), o.at[13], height);
    }
    body
}

/// The body of an object by its model's box alone
#[cfg(test)]
pub(super) fn box_body(o: &MapObject, bounds: (V3, V3)) -> ObjectBody {
    body(o, None, Some(bounds))
}

/// The box round a model's corners
pub(super) fn model_bounds(model: &crate::map::Object) -> Option<(V3, V3)> {
    model.vertices.iter().fold(None, |b: Option<(V3, V3)>, v| {
        let p = [v.x, v.y, v.z];
        Some(b.map_or((p, p), |(lo, hi)| (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k])))))
    })
}

impl Sim {
    /// Puts the level's objects with records into play, or takes them out of it
    pub fn set_map_objects(&mut self, on: bool) {
        // The same setting again changes nothing: the rules are put into the sim before every tick
        if self.map_objects == on {
            return;
        }
        self.map_objects = on;
        if on && self.objects.is_empty() {
            self.objects = self.level.map_objects();
            let drawn = self.level.drawn().objects;
            let bodies = self.objects.iter().map(|o| body(o, o.model.map(|m| &drawn[m]), o.model.and_then(|m| model_bounds(&drawn[m])))).collect();
            self.world.add_objects(bodies);
            self.object_states = self.objects.iter().map(|o| {
                let bounds = [o.model, o.broken_model.or(o.model)].map(|m| m.and_then(|m| model_bounds(&drawn[m])));
                let mut state = ObjectState::whole(&o.toughness, bounds);
                for (stage, m) in [o.model, o.broken_model.or(o.model)].into_iter().enumerate() {
                    if let (Some(m), Some((lo, _))) = (m, bounds[stage]) {
                        let points: Vec<V3> = drawn[m].vertices.iter().map(|v| [v.x, v.y, v.z]).collect();
                        state.feet[stage] = super::fall::foot_of(&points, lo);
                    }
                }
                state
            }).collect();
        }
        for k in 0..self.objects.len() {
            self.world.set_object_stage(k, if on { self.object_stage(k) } else { GONE });
        }
    }

    /// Whether a bullet goes through the object it strikes first (among the faces of `rooms` if given, else what is
    /// solid around the players): the object, how far along, and the energy it keeps. As a door's leaf
    /// (`Sim::pierce`), by the resistance of the object's material.
    pub(super) fn pierce_object(&self, eye: V3, dir: V3, ammo: Option<&(String, bool)>, energy: Option<f32>, flown: f32, rooms: Option<&[u32]>) -> Option<(usize, f32, f32)> {
        let hit = match rooms {
            Some(rooms) => self.world.bullet_hit_in(eye, dir, 20000.0, rooms),
            None => self.world.bullet_hit(eye, dir, 20000.0),
        }?;
        let object = hit.thing?;
        let gunfire = self.gunfire.as_ref()?;
        let (name, suppressed) = ammo?;
        let ammo = gunfire.ammo(name, *suppressed)?;
        let there = gunfire.held_energy(ammo, energy.unwrap_or(ammo.kill_energy), (flown + hit.dist) / grenade::UNITS_PER_METER);
        let left = crate::door::pierces(there, crate::door::resistance(&self.objects.get(object)?.material), ammo.penetration)?;
        Some((object, hit.dist, left))
    }

    /// Whether object `k` is whole (0), broken (1) or gone (`collision::GONE`)
    pub fn object_stage(&self, k: usize) -> usize {
        self.object_states.get(k).map_or(0, |s| s.stage)
    }

    /// `damage` done to object `k` at `from`, by a bullet or a blast of `by`
    pub(super) fn harm_object(&mut self, k: usize, damage: u32, from: V3, bullet: bool, by: Occupant, ev: &mut Vec<Event>) {
        if !self.map_objects {
            return;
        }
        let (Some(o), Some(&state)) = (self.objects.get(k).cloned(), self.object_states.get(k)) else { return };
        if state.stage == GONE {
            return;
        }
        if bullet {
            if let Some(name) = o.hit_sound.clone() {
                ev.push(Event::HitSound { name, at: from, by: None, time: self.time });
            }
        }
        let class = toughness_class(if state.stage == 0 { &o.toughness } else { &o.broken_toughness });
        if class == UNBREAKABLE {
            return;
        }
        // A bullet takes nothing from what is left of a heavy thing till it is destroyed
        let destroy = state.destroy - if !bullet || class <= 1 { damage as i32 } else { 0 };
        let break_points = state.break_points - damage as i32;
        let mut stage = state.stage;
        if break_points <= 0 && stage == 0 && o.broken_at.is_some() {
            stage = 1;
            self.object_states[k].stage = stage;
            self.world.set_object_stage(k, stage);
            ev.push(Event::Log(format!("t={:.2} object {} broke", self.time, o.name)));
            if let Some(name) = o.broken_sound.clone() {
                ev.push(Event::Sound { name, at: Some(placed(&self.object_matrix(k, true), [0.0; 3])), gain: 1.0, by: None });
            }
            if toughness_class(&o.broken_toughness) == UNBREAKABLE {
                return;
            }
        }
        self.object_states[k].destroy = destroy;
        self.object_states[k].break_points = break_points;
        if destroy <= 0 {
            self.destroy_object(k, &o, stage, damage, from, by, ev);
        }
    }

    /// Object `k`, at `stage`, is destroyed by `damage` done at `from`
    fn destroy_object(&mut self, k: usize, o: &MapObject, stage: usize, mut damage: u32, mut from: V3, by: Occupant, ev: &mut Vec<Event>) {
        let at = self.object_matrix(k, stage == 1);
        let place = placed(&at, [0.0; 3]);
        // Gone for any blast or bullet from here on; its faces go at the end of the tick
        self.object_states[k].stage = GONE;
        self.gone_objects.push(k);
        ev.push(Event::Log(format!("t={:.2} object {} destroyed", self.time, o.name)));
        let explosion = EXPLOSIONS.iter().find(|e| e.0 == o.effect);
        if let Some(&(_, record, _)) = explosion {
            from = [place[0], place[1] + EXPLOSION_RISE, place[2]];
            damage = self.ecm.explosion(record).map_or(0, |class| self.ecm.non_human_damage(class.zone_at(from, None, from).0, 0.0));
        }
        let bounds = self.object_states[k].bounds[stage.min(1)];
        if let (false, Some(bounds)) = (o.pieces.is_empty(), bounds) {
            // Turned and moved with the object, its sizes left out
            let turn: [V3; 3] = std::array::from_fn(|c| {
                let column = [at[c * 4], at[c * 4 + 1], at[c * 4 + 2]];
                let long = dist3(column, [0.0; 3]);
                column.map(|x| if long > 0.0 { x / long } else { 0.0 })
            });
            let (lo, hi) = super::device_break::piece_box(bounds);
            next_rng(&mut self.rng);
            let start = |rng: &mut u64| {
                let local: V3 = std::array::from_fn(|a| crate::debris::between(rng, lo[a], hi[a]));
                std::array::from_fn(|a| place[a] + turn[0][a] * local[0] + turn[1][a] * local[1] + turn[2][a] * local[2])
            };
            let has_model = |name: &str| crate::util::find_named(std::path::Path::new("data/model"), name).is_some();
            let pieces = crate::debris::scattered(&o.pieces, o.piece_scale, start, from, damage / 2, self.debris_count, self.rng, |p| self.piece_in_room(p), has_model);
            self.debris.extend(pieces);
        }
        if let Some(name) = o.destroyed_sound.clone() {
            ev.push(Event::Sound { name, at: Some(place), gain: 1.0, by: None });
        }
        self.effect_blast(&o.effect, place, by, ev);
        if let Some(bounds) = bounds {
            self.start_falls_over(&at, bounds, o.room);
        }
    }

    /// The explosion the effect word `effect` sets off for an object destroyed at `place`; most words set off none
    pub(super) fn effect_blast(&mut self, effect: &str, place: V3, by: Occupant, ev: &mut Vec<Event>) {
        let Some(&(_, record, size)) = EXPLOSIONS.iter().find(|e| e.0 == effect) else { return };
        let first = ev.len();
        self.blast([place[0], place[1] + EXPLOSION_RISE, place[2]], by, None, record, None, None, ev);
        if let Some(Event::Blast { scale, .. }) = ev[first..].iter_mut().find(|e| matches!(e, Event::Blast { .. })) {
            *scale = size;
        }
    }

    /// The faces of the objects destroyed this tick go
    pub(super) fn drop_gone_objects(&mut self) {
        for k in std::mem::take(&mut self.gone_objects) {
            self.world.set_object_stage(k, GONE);
        }
    }

    /// The blast of the class `record` at `blast` on the objects it reaches, each judged before any of them goes: by
    /// the middle of its model's box
    pub(super) fn blast_objects(&mut self, blast: V3, room: Option<u32>, axis: Option<V3>, record: &str, by: Occupant, ev: &mut Vec<Event>) {
        if !self.map_objects || self.objects.is_empty() {
            return;
        }
        let Some(class) = self.ecm.explosion(record).cloned() else { return };
        let walk = self.blast_walk(blast, record, room);
        let mut reached = Vec::new();
        for (k, (o, state)) in self.objects.iter().zip(&self.object_states).enumerate() {
            if state.stage >= GONE {
                continue;
            }
            let Some((lo, hi)) = state.bounds[state.stage] else { continue };
            let at = self.object_matrix(k, state.stage == 1);
            let middle = placed(&at, std::array::from_fn(|a| (lo[a] + hi[a]) * 0.5));
            let (zone, radius) = class.zone_at(blast, axis, middle);
            let meters = dist3(blast, middle) / grenade::UNITS_PER_METER;
            if meters < radius && self.flash_room(middle, None).is_none_or(|r| walk.reaches_room(r)) && self.blast_path(room, blast, middle, 0.0, None) {
                reached.push((k, self.ecm.non_human_damage(zone, meters)));
            }
        }
        for (k, damage) in reached {
            self.harm_object(k, damage, blast, false, by, ev);
        }
    }


    /// A new round: every object whole again
    pub(super) fn reset_objects(&mut self) {
        self.gone_objects.clear();
        for k in 0..self.object_states.len() {
            if self.object_states[k].fallen != 0.0 {
                self.world.move_object(k, -self.object_states[k].fallen);
            }
            if self.object_states[k].stage != 0 {
                self.world.set_object_stage(k, 0);
            }
            let feet = self.object_states[k].feet;
            self.object_states[k] = ObjectState { feet, ..ObjectState::whole(&self.objects[k].toughness, self.object_states[k].bounds) };
        }
    }

    /// The objects as a server says they are: those not whole, each with its stage
    pub fn apply_object_stages(&mut self, stages: &[(u16, u8)]) {
        // In rising order of their numbers (`net::proto` refuses any other), so one walk of both lists does
        let mut said = stages.iter().peekable();
        for k in 0..self.object_states.len() {
            let stage = said.next_if(|s| s.0 as usize == k).map_or(0, |s| (s.1 as usize).min(GONE));
            if self.map_objects && self.object_states[k].stage != stage {
                self.object_states[k].stage = stage;
                self.world.set_object_stage(k, stage);
            }
        }
    }
}
