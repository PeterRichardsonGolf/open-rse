//! A device put down, under fire and in a blast (`Sim::objects_break`): a remote sensor, jammer or
//! decoy is destroyed by enough of it and throws its pieces; a charge or mine goes off at any.

use super::*;
use std::rc::Rc;

use crate::debris;
use crate::equipment::ChargeKind;
use crate::gadget::{seat_matrix, turned_matrix, Placed, Puck, Seat};

/// What a bullet striking a remote device sounds like
const PUCK_HIT_SOUND: &str = "C_BLMTTK.WAV";
/// The model of the pieces a remote device throws, and the least and most it is scaled
const PUCK_PIECE: &str = "metaldarkpln1.qob";
const PUCK_PIECE_SCALE: (f32, f32) = (0.25, 0.5);
/// How much of each size of a destroyed thing's box is taken off it on each side, for where its pieces start
const PIECES_BOX_LESS: f32 = 0.3;
/// What a remote device takes from a bullet's energy, times the round's door number
const PUCK_RESISTANCE: f32 = 400.0;

/// A device's model: its box, and its faces, each with its normal
pub(crate) struct DeviceModel {
    pub bounds: (V3, V3),
    pub faces: Vec<([V3; 3], V3)>,
    /// The point of it that comes to rest when it falls
    pub foot: V3,
}

/// The box the pieces of a thing with the model box `lo`..`hi` start in
pub(super) fn piece_box((lo, hi): (V3, V3)) -> (V3, V3) {
    let cut: V3 = std::array::from_fn(|k| (hi[k] - lo[k]) * PIECES_BOX_LESS);
    (std::array::from_fn(|k| lo[k] + cut[k]), std::array::from_fn(|k| hi[k] - cut[k]))
}

/// How far along the line from `eye` along the unit `dir` it first meets, from their front, one of `faces` placed by `m`
pub(super) fn faces_met(m: &[f32; 16], faces: &[([V3; 3], V3)], eye: V3, dir: V3) -> Option<f32> {
    faces
        .iter()
        .filter_map(|&(corners, n)| {
            let way: V3 = std::array::from_fn(|k| m[k] * n[0] + m[4 + k] * n[1] + m[8 + k] * n[2]);
            if way[0] * dir[0] + way[1] * dir[1] + way[2] * dir[2] >= 0.0 {
                return None;
            }
            let [a, b, c] = corners.map(|p| placed(m, p));
            crate::combat::ray_triangle(eye, dir, a, b, c)
        })
        .min_by(f32::total_cmp)
}

/// A device as it was found: a charge or a remote device, where it was and whose
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Found {
    charge: bool,
    pos: V3,
    by: usize,
}

/// A device a bullet struck: its damage to things, where, and along what way
pub(super) struct DeviceHit {
    found: Found,
    damage: u32,
    at: V3,
}

impl Found {
    pub(super) fn charge(c: &Placed) -> Found {
        Found { charge: true, pos: c.pos, by: c.by }
    }

    fn puck(p: &Puck) -> Found {
        Found { charge: false, pos: p.pos, by: p.by }
    }
}

/// `p` of a model placed by the column-major matrix `m`, in the world
fn placed(m: &[f32; 16], p: V3) -> V3 {
    std::array::from_fn(|k| m[k] * p[0] + m[4 + k] * p[1] + m[8 + k] * p[2] + m[12 + k])
}

/// How far along the line from `eye` along the unit `dir` it meets the box `lo`..`hi` placed by `m`
pub(super) fn box_met(m: &[f32; 16], (lo, hi): (V3, V3), eye: V3, dir: V3) -> Option<f32> {
    let (mut near, mut far) = (0.0f32, f32::INFINITY);
    for axis in 0..3 {
        let along = |v: V3| m[axis * 4] * v[0] + m[axis * 4 + 1] * v[1] + m[axis * 4 + 2] * v[2];
        let from = along(std::array::from_fn(|k| eye[k] - m[12 + k]));
        let way = along(dir);
        if way.abs() < 1e-9 {
            if from < lo[axis] || from > hi[axis] {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo[axis] - from) / way, (hi[axis] - from) / way);
        near = near.max(a.min(b));
        far = far.min(a.max(b));
    }
    (near <= far).then_some(near)
}

impl Sim {
    /// The model `file`, read once
    fn device_model(&mut self, file: &str) -> Option<Rc<DeviceModel>> {
        let read = || {
            let path = crate::util::find_named(std::path::Path::new("data/model"), file)?;
            let model = crate::map::read_model(&path).ok()?;
            let points = model.geometries.objects.iter().flat_map(|o| &o.vertices);
            let bounds = points.fold(None, |b: Option<(V3, V3)>, v| {
                let p = [v.x, v.y, v.z];
                Some(b.map_or((p, p), |(lo, hi)| (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k])))))
            })?;
            // Without the faces whose picture lets a bullet through
            let properties = crate::cxp::TextureProperties::load_or_warn();
            let faces = crate::level::model_faces(&model.geometries.objects, |m| {
                model.materials.materials.get(m).and_then(|m| properties.of_material(&m.filename)).is_some_and(|p| p.gun_pass)
            });
            let points: Vec<V3> = model.geometries.objects.iter().flat_map(|o| &o.vertices).map(|v| [v.x, v.y, v.z]).collect();
            let foot = super::fall::foot_of(&points, bounds.0);
            Some(Rc::new(DeviceModel { bounds, faces: faces.into_iter().map(|(corners, n, _)| (corners, n)).collect(), foot }))
        };
        self.device_models.entry(file.to_string()).or_insert_with(read).clone()
    }

    /// Where a charge stands as it is drawn, and its model
    pub(super) fn charge_stand(&mut self, i: usize) -> Option<([f32; 16], Rc<DeviceModel>)> {
        let c = self.gadgets.placed.get(i)?.clone();
        let model = self.device_model(c.model.as_deref()?)?;
        let (lo, hi) = model.bounds;
        let seat = Seat { facing: c.facing, normal: c.normal, on_door: c.door.is_some() };
        Some((seat_matrix(c.pos, &seat, lo, hi), model))
    }

    pub(super) fn puck_stand(&mut self, i: usize) -> Option<([f32; 16], Rc<DeviceModel>)> {
        let p = self.gadgets.pucks.get(i)?.clone();
        let model = self.device_model(p.model.as_deref()?)?;
        Some((turned_matrix(p.pos, p.turn()), model))
    }

    /// Marks the devices a bullet of `ammo` meets within `reach` of `eye` along `dir`, having flown `gone` to get
    /// there, the ones in `past` left out. A remote device takes of the bullet's energy: the first such one met, its
    /// distance and the energy the bullet keeps, none where it stops it.
    pub(super) fn devices_struck(&mut self, eye: V3, dir: V3, reach: f32, ammo: Option<&(String, bool)>, energy: Option<f32>, gone: f32, past: &[Found]) -> Option<(f32, Option<f32>, Found)> {
        let mut met = Vec::new();
        for i in 0..self.gadgets.placed.len() {
            let Some((m, model)) = self.charge_stand(i) else { continue };
            let c = &self.gadgets.placed[i];
            let t = if c.kind == ChargeKind::Breaching { faces_met(&m, &model.faces, eye, dir) } else { box_met(&m, model.bounds, eye, dir) };
            met.extend(t.map(|t| (Found::charge(c), t)));
        }
        for i in 0..self.gadgets.pucks.len() {
            let Some((m, model)) = self.puck_stand(i) else { continue };
            met.extend(box_met(&m, model.bounds, eye, dir).map(|t| (Found::puck(&self.gadgets.pucks[i]), t)));
        }
        met.retain(|(found, t)| *t <= reach && !past.contains(found));
        met.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (found, t) in met {
            let chart = self.gunfire.as_ref().zip(ammo).and_then(|(g, (name, suppressed))| Some((g, g.ammo(name, *suppressed)?)));
            let meters = (gone + t) / grenade::UNITS_PER_METER;
            let damage = chart.map(|(g, ammo)| g.thing_damage(ammo, energy.unwrap_or(ammo.kill_energy), meters));
            let at = std::array::from_fn(|k| eye[k] + dir[k] * t);
            self.device_hits.push(DeviceHit { found, damage: damage.unwrap_or(0), at });
            if !found.charge {
                let left = chart.and_then(|(g, ammo)| crate::door::pierces(g.held_energy(ammo, energy.unwrap_or(ammo.kill_energy), meters), PUCK_RESISTANCE, ammo.penetration));
                return Some((t, left, found));
            }
        }
        None
    }

    /// What the bullet that has flown did to the devices it met
    pub(super) fn harm_struck_devices(&mut self, ev: &mut Vec<Event>) {
        for hit in std::mem::take(&mut self.device_hits) {
            if !hit.found.charge && self.gadgets.pucks.iter().any(|p| Found::puck(p) == hit.found) {
                ev.push(Event::Sound { name: PUCK_HIT_SOUND.to_string(), at: Some(hit.at), gain: 1.0, by: None });
            }
            self.harm_device(hit.found, hit.damage, hit.at, ev);
        }
    }

    /// `damage` done at `from` to remote device `i`
    pub(super) fn harm_puck(&mut self, i: usize, damage: u32, from: V3, ev: &mut Vec<Event>) {
        self.gadgets.pucks[i].points -= damage as i32;
        if self.gadgets.pucks[i].points <= 0 {
            self.destroy_puck(i, from, damage, ev);
        }
    }

    /// `damage` done at `from` to the device `found`, if it is still there
    fn harm_device(&mut self, found: Found, damage: u32, from: V3, ev: &mut Vec<Event>) {
        if found.charge {
            if let Some(i) = self.gadgets.placed.iter().position(|c| Found::charge(c) == found) {
                self.set_off(i, ev);
            }
            return;
        }
        let Some(i) = self.gadgets.pucks.iter().position(|p| Found::puck(p) == found) else { return };
        self.harm_puck(i, damage, from, ev);
    }

    /// Remote device `i` is gone, and throws its pieces away from `from`, at the speed half the `damage` gives
    fn destroy_puck(&mut self, i: usize, from: V3, damage: u32, ev: &mut Vec<Event>) {
        let stand = self.puck_stand(i);
        let p = self.gadgets.pucks.remove(i);
        ev.push(Event::Log(format!("t={:.2} remote {:?} of player {} destroyed", self.time, p.kind, p.by)));
        let Some((m, model)) = stand else { return };
        let (lo, hi) = piece_box(model.bounds);
        next_rng(&mut self.rng);
        let start = |rng: &mut u64| placed(&m, std::array::from_fn(|k| debris::between(rng, lo[k], hi[k])));
        let has_model = |name: &str| crate::util::find_named(std::path::Path::new("data/model"), name).is_some();
        let pieces = debris::scattered(&[PUCK_PIECE.to_string()], PUCK_PIECE_SCALE, start, from, damage / 2, self.debris_count, self.rng, |p| self.piece_in_room(p), has_model);
        self.debris.extend(pieces);
        let room = self.flash_room(p.pos, None);
        self.start_falls_over(&m, model.bounds, room);
    }

    /// The blast of the class `record` at `blast`, in `room` where that is known, on the devices it reaches, each
    /// judged before any of them goes
    pub(super) fn blast_devices(&mut self, blast: V3, room: Option<u32>, axis: Option<V3>, record: &str, ev: &mut Vec<Event>) {
        if !self.objects_break || (self.gadgets.placed.is_empty() && self.gadgets.pucks.is_empty()) {
            return;
        }
        let Some(class) = self.ecm.explosion(record).cloned() else { return };
        let walk = self.blast_walk(blast, record, room);
        let mut devices = Vec::new();
        for i in 0..self.gadgets.placed.len() {
            let stand = self.charge_stand(i);
            let c = &self.gadgets.placed[i];
            let middle = stand.map_or_else(
                || std::array::from_fn(|k| c.pos[k] + c.normal[k] * super::gadgets::OFF_SURFACE),
                |(m, model)| placed(&m, std::array::from_fn(|k| (model.bounds.0[k] + model.bounds.1[k]) * 0.5)),
            );
            devices.push((Found::charge(c), middle));
        }
        for i in 0..self.gadgets.pucks.len() {
            let stand = self.puck_stand(i);
            let p = &self.gadgets.pucks[i];
            let middle = stand.map_or_else(
                || std::array::from_fn(|k| p.pos[k] + p.normal[k] * super::gadgets::OFF_SURFACE),
                |(m, model)| placed(&m, std::array::from_fn(|k| (model.bounds.0[k] + model.bounds.1[k]) * 0.5)),
            );
            devices.push((Found::puck(p), middle));
        }
        let reached: Vec<(Found, u32)> = devices
            .into_iter()
            .filter_map(|(found, at)| {
                if self.flash_room(at, None).is_some_and(|r| !walk.reaches_room(r)) {
                    return None;
                }
                let (zone, radius) = class.zone_at(blast, axis, at);
                let meters = dist3(blast, at) / grenade::UNITS_PER_METER;
                (meters < radius && self.blast_path(room, blast, at, 0.0, None)).then(|| (found, self.ecm.non_human_damage(zone, meters)))
            })
            .collect();
        for (found, damage) in reached {
            self.harm_device(found, damage, blast, ev);
        }
    }
}
