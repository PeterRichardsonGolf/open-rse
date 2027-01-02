//! What a blast's light reaches: the doorways a flashbang lights (see `doorlight`), those of the room it goes off
//! in when the map marks that room small, and the rooms its light patch lies in

use super::*;
use crate::blastlight::BlastLight;
use crate::doorlight::DoorLight;

impl Sim {
    /// The sheets a flashbang going off at `c` lights: none unless its room is marked small
    pub fn door_lights(&self, c: V3) -> Vec<DoorLight> {
        let Some(room) = self.flash_room(c, None) else { return Vec::new() };
        let small = self.visibility.index_of(room).is_some_and(|i| self.level.rooms().rooms[i].flash_space == crate::map::FlashSpace::Small);
        if !small {
            return Vec::new();
        }
        let shut = self.ray_portals();
        let openings = self.level.portals().iter().enumerate().filter(|(i, _)| !shut.get(*i).copied().unwrap_or(false));
        crate::doorlight::lay(c, room, openings.map(|(i, p)| (self.visibility.polygon(i), p.room, p.opposite_room)))
    }

    /// The light patch of a blast at `c`, `half` its half side, for `seconds`: on the surfaces of the room it goes
    /// off in, and through each of that room's openings that is not shut and is nearer than `half`, on those of the
    /// room beyond, there from the opening's nearest point and smaller by the way to it. No other room is lit. Where
    /// a level's rooms cannot be told apart, everything near is.
    pub fn light_patch(&self, c: V3, half: f32, seconds: f32) -> BlastLight {
        let patch = |at: V3, near: &[[V3; 3]], half: f32| BlastLight::spotlight(at, near, half, seconds);
        // The faces are looked for half as far again: the patch is a square
        let start = if self.level.every_room() { None } else { self.flash_room(c, None) };
        let Some(room) = start else { return patch(c, &self.world.solid_tris_near(c, half * 1.5), half) };
        let mut light = patch(c, &self.world.solid_tris_of_room(room, c, half * 1.5), half);
        let shut = self.ray_portals();
        for (i, p) in self.level.portals().iter().enumerate() {
            let beyond = if p.room == room { p.opposite_room } else if p.opposite_room == room { p.room } else { continue };
            if shut.get(i).copied().unwrap_or(false) {
                continue;
            }
            let Some((at, d)) = crate::grenade::doorway_nearest(self.visibility.polygon(i), c) else { continue };
            let left = half - d.sqrt();
            if left > 0.0 {
                light.lit.extend(patch(at, &self.world.solid_tris_of_room(beyond, at, left * 1.5), left).lit);
            }
        }
        light
    }
}
