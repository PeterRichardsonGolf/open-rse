//! The objects of a mission's objectives under fire (`Sim::objective_objects`): destroyed by anyone's bullets and blasts
//! by how tough their files say they are, and then out of the world, with their conditions told.

use super::*;
use super::map_objects::POINTS;
use crate::gadget::{turned_matrix, Met};
use crate::mapobject::{toughness_class, UNBREAKABLE};

impl Sim {
    /// The objective objects as a server says they are: a snapshot's objects not whole number them after the map's own
    pub fn apply_objectives_gone(&mut self, stages: &[(u16, u8)]) {
        if !self.objective_objects {
            return;
        }
        let first = self.objects.len();
        for (i, o) in self.gadgets.objects.iter_mut().enumerate() {
            o.wear.gone = stages.iter().any(|s| s.0 as usize == first + i);
        }
    }

    /// `damage` done to objective object `i`, by a bullet striking it at `at` or by a blast. As on an object of the
    /// map: a blast's points add up, and a bullet takes none from a heavy thing or an extraheavy one
    pub(super) fn harm_objective(&mut self, i: usize, damage: u32, bullet: bool, at: V3, by: Occupant, ev: &mut Vec<Event>) {
        if !self.objective_objects {
            return;
        }
        let time = self.time;
        let Some(o) = self.gadgets.objects.get_mut(i).filter(|o| !o.wear.gone) else { return };
        if bullet {
            if let Some(name) = o.destroyed.hit_sound.clone() {
                ev.push(Event::HitSound { name, at, by: None, time });
            }
        }
        let class = toughness_class(&o.destroyed.category);
        if class == UNBREAKABLE || (bullet && class > 1) {
            return;
        }
        o.wear.taken = o.wear.taken.saturating_add(damage);
        if o.wear.taken >= POINTS[class].0 as u32 {
            self.destroy_objective(i, by, ev);
        }
    }

    /// Objective object `i` is destroyed: its blast by its file's word, its sound, what stood on it falls, and it is
    /// gone. Its conditions are told, whether their turn has come or not
    pub(super) fn destroy_objective(&mut self, i: usize, by: Occupant, ev: &mut Vec<Event>) {
        let Some(o) = self.gadgets.objects.get_mut(i).filter(|o| !o.wear.gone) else { return };
        o.wear.gone = true;
        let (name, pos, turn, what) = (o.name.clone(), o.pos, o.turn, o.destroyed.clone());
        let bounds = o.body.as_ref().map(|b| (b.lo, b.hi));
        ev.push(Event::Log(format!("t={:.2} mission object {name} destroyed", self.time)));
        self.effect_blast(&what.effect, pos, by, ev);
        if let Some(sound) = what.sound {
            ev.push(Event::Sound { name: sound, at: Some(pos), gain: 1.0, by: None });
        }
        if let Some(bounds) = bounds {
            let room = self.flash_room(pos, None);
            self.start_falls_over(&turned_matrix(pos, turn), bounds, room);
        }
        if let Some(r) = self.rules.as_mut() {
            r.tracker.object_gone(&name);
        }
    }

    /// Marks the objective objects a bullet of `ammo` meets within `reach` of `eye` along `dir`, having flown `gone` to
    /// get there. It takes nothing from the bullet, and one bullet strikes each once
    pub(super) fn strike_objectives(&mut self, eye: V3, dir: V3, reach: f32, ammo: Option<&(String, bool)>, energy: Option<f32>, gone: f32) {
        if !self.objective_objects {
            return;
        }
        for (i, o) in self.gadgets.objects.iter().enumerate() {
            let Some(Met::At(t) | Met::End(_, t)) = o.met_at(eye, dir).filter(|_| !o.wear.gone) else { continue };
            if t > reach || self.objective_hits.iter().any(|h| h.0 == i) {
                continue;
            }
            let chart = self.gunfire.as_ref().zip(ammo).and_then(|(g, (name, suppressed))| Some((g, g.ammo(name, *suppressed)?)));
            let meters = (gone + t.max(0.0)) / grenade::UNITS_PER_METER;
            let damage = chart.map_or(0, |(g, ammo)| g.thing_damage(ammo, energy.unwrap_or(ammo.kill_energy), meters));
            let at = std::array::from_fn(|k| eye[k] + dir[k] * t.max(0.0));
            self.objective_hits.push((i, damage, at));
        }
    }

    /// What the bullet that has flown did to the objective objects it met
    pub(super) fn harm_struck_objectives(&mut self, by: Occupant, ev: &mut Vec<Event>) {
        for (i, damage, at) in std::mem::take(&mut self.objective_hits) {
            self.harm_objective(i, damage, true, at, by, ev);
        }
    }

    /// The blast of the class `record` at `blast` on the objective objects it reaches, each judged before any of them
    /// goes: by the middle of its model's box
    pub(super) fn blast_objectives(&mut self, blast: V3, room: Option<u32>, axis: Option<V3>, record: &str, by: Occupant, ev: &mut Vec<Event>) {
        if !self.objective_objects || self.gadgets.objects.is_empty() {
            return;
        }
        let Some(class) = self.ecm.explosion(record).cloned() else { return };
        let walk = self.blast_walk(blast, record, room);
        let mut reached = Vec::new();
        for (i, o) in self.gadgets.objects.iter().enumerate().filter(|(_, o)| !o.wear.gone) {
            let middle = o.middle();
            let (zone, radius) = class.zone_at(blast, axis, middle);
            let meters = dist3(blast, middle) / grenade::UNITS_PER_METER;
            if meters < radius && self.flash_room(middle, None).is_none_or(|r| walk.reaches_room(r)) && self.blast_path(room, blast, middle, 0.0, None) {
                reached.push((i, self.ecm.non_human_damage(zone, meters)));
            }
        }
        for (i, damage) in reached {
            self.harm_objective(i, damage, false, blast, by, ev);
        }
    }
}
