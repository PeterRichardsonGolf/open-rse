//! The small sounds of a game under `Rules::small_sounds`: a grenade's bounce by the material of
//! the face it strikes, a man's floor becoming water or his climbing out of it, and the landing of a fall.
//! The player's man, one the AI plays and every other man make them alike.

use super::*;

/// A man steps from another floor onto water
pub const WATER_IN: &str = "F_INWAT.WAV";
/// A man starts to climb a ledge from water
pub const WATER_OUT: &str = "F_OUTWAT.WAV";
/// A terrorist's or a hostage's landing from a fall
pub const LANDING_SOUND_OTHER: &str = "F_FL_MH.WAV";
pub const LANDING_SOUND_OTHER_FEMALE: &str = "F_FL_FH.WAV";
/// The floor's material that is water
const WATER: u32 = 9;

/// The priority a sound of these plays with, for whoever watches man `me`
pub fn priority(name: &str, by: Option<SoundBy>, me: usize) -> Option<u8> {
    let is = |names: &[&str]| names.iter().any(|n| name.eq_ignore_ascii_case(n));
    if is(&[WATER_IN, WATER_OUT]) {
        Some(2)
    } else if is(&[LANDING_SOUND, LANDING_SOUND_FEMALE, LANDING_SOUND_OTHER, LANDING_SOUND_OTHER_FEMALE]) {
        Some(if by == Some(SoundBy::Player(me)) { 9 } else { 4 })
    } else {
        None
    }
}

impl Sim {
    /// The bounce sound of the face `b` struck; none for a face with no material and for what is
    /// no part of the level
    pub(super) fn struck_bounce_name(&self, b: &grenade::Bounce) -> Option<&'static str> {
        let material = b.material.filter(|_| b.level)?;
        crate::stp::bounce_sound(self.surfaces.get(material).copied().flatten()?)
    }

    /// The landing of a character's fall
    pub(super) fn character_landing_sound(&mut self, i: usize, ev: &mut Vec<Event>) {
        let n = &self.npcs[i];
        let name = match (n.terrorist || self.is_hostage(i), n.female) {
            (true, false) => LANDING_SOUND_OTHER,
            (true, true) => LANDING_SOUND_OTHER_FEMALE,
            (false, false) => LANDING_SOUND,
            (false, true) => LANDING_SOUND_FEMALE,
        };
        ev.push(Event::CharacterLanding { name: name.to_string(), at: [n.pos[0], n.floor, n.pos[2]], by: Some(SoundBy::Npc(i)) });
    }

    /// Reads every man's floor, and the sounds of one whose floor becomes water, and of one who
    /// starts to climb a ledge from water. A fall changes his floor to the one under him at once.
    /// Who hears them hears a footstep, whether or not footsteps are heard: they are no steps.
    pub(super) fn water_sounds(&mut self, ev: &mut Vec<Event>) {
        if !self.small_sounds {
            return;
        }
        self.apply_union_rooms();
        self.player_floors.resize(self.players.len(), None);
        self.npc_floors.resize(self.npcs.len(), None);
        for i in 0..self.players.len() {
            let p = &self.players[i];
            if !p.active || p.respawn_at.is_some() {
                self.player_floors[i] = None;
                continue;
            }
            let (at, climbing) = (p.player.pos, p.climbing.is_some());
            if p.ladder.is_none() {
                self.wade(Actor::Player(i), at, climbing, ev);
            }
        }
        for i in 0..self.npcs.len() {
            let n = &self.npcs[i];
            if !n.in_play() || n.health.is_dead() {
                self.npc_floors[i] = None;
                continue;
            }
            let at = [n.pos[0], n.floor, n.pos[2]];
            if n.ladder.is_none() {
                self.wade(Actor::Npc(i), at, false, ev);
            }
        }
    }

    fn wade(&mut self, who: Actor, at: V3, climbing: bool, ev: &mut Vec<Event>) {
        let new = if climbing {
            None
        } else {
            // With no floor list, the face under his feet
            let face = match self.sht.as_ref().filter(|_| self.world.floor_list()) {
                Some(sht) => self.listed_floor(sht, who, at),
                None => self.face_under(at),
            };
            match face.and_then(|m| Some((m, self.surfaces.get(m).copied().flatten()?))) {
                Some(floor) => Some(floor),
                None => return,
            }
        };
        let known = match who {
            Actor::Player(i) => &mut self.player_floors[i],
            Actor::Npc(i) => &mut self.npc_floors[i],
        };
        let water = |f: Option<(usize, u32)>| f.map(|f| f.1 == WATER);
        let name = match (water(std::mem::replace(known, new)), water(new)) {
            (Some(false), Some(true)) => WATER_IN,
            (Some(true), None) => WATER_OUT,
            _ => return,
        };
        let range = self.range_or(name, hearing::SOURCE_RANGE);
        let (by, maker) = match who {
            Actor::Player(i) => (SoundBy::Player(i), None),
            Actor::Npc(i) => (SoundBy::Npc(i), Some(i)),
        };
        self.emit(at, hearing::Kind::Footstep.bit(), self.side_of(by), range, maker);
        ev.push(Event::Sound { name: name.to_string(), at: Some(at), gain: 1.0, by: Some(by) });
    }
}

#[cfg(test)]
#[path = "tests/small_sounds.rs"]
mod tests;
