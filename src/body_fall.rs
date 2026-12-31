//! What is heard as a man who was killed reaches the floor: the floor's sound of a body, by its material, and with it the
//! sound of the gear he carries, by how his gun is held. Once for each fall, as his head comes near the height of his feet;
//! the same for the man played, the AI's men, one watched, and terrorists. A hostage has no gear to be heard, water covers
//! it, and a floor of no known material gives neither.

use std::collections::HashMap;

use crate::sim::characters::{fall_frame, Characters, FallClock, Npc};
use crate::combat::NpcState;
use crate::sim::{Held, Sim};
use crate::stp::body_fall_sound;

type V3 = [f32; 3];

/// How far over his feet the head of a falling man still is when he is heard to reach the floor
pub const HEAD_DOWN: f32 = 20.0;

/// The material of deep water (see `stp`), which covers the sound of the gear
const WATER: u32 = 9;

/// The gear's sound by how the gun in hand is held (`weapon::Weapon::hold`); none for one with no gun in hand
pub fn gear_sound(hold: Option<&str>) -> &'static str {
    match hold {
        Some("pistol") => "C_EQPS.WAV",
        Some("long arm" | "sniper") => "C_EQLG.WAV",
        None | Some("none") => "C_EQLT.WAV",
        Some(_) => "C_EQSB.WAV",
    }
}

/// The sounds of a man falling on `material`: `gear` his gear's, none for a hostage
pub fn sounds(material: Option<u32>, gear: Option<&'static str>) -> Vec<&'static str> {
    let Some(material) = material else { return Vec::new() };
    body_fall_sound(material).into_iter().chain(gear.filter(|_| material != WATER)).collect()
}

/// Whose body it is
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Who {
    Player(usize),
    Npc(usize),
}

impl From<Who> for crate::eventlog::Actor {
    fn from(who: Who) -> Self {
        match who {
            Who::Player(slot) => Self::Player(slot),
            Who::Npc(i) => Self::Npc(i),
        }
    }
}

/// The falls heard so far
#[derive(Clone, Default)]
pub struct BodyFalls {
    seen: HashMap<Who, (f32, bool)>,
}

/// How far over its feet the head of `body` is at `now`, falling with `fall` (the motion and since when), and whether the
/// fall is over
fn falling_head(chars: &Characters, body: &Npc, fall: (&'static str, f32), now: f32, falls: FallClock) -> Option<(f32, bool)> {
    let head = chars.body(body).1?.skeleton.bones.iter().position(|b| b.name == crate::death_view::EYE_BONE)?;
    let place = chars.placement(body);
    let at = place.to_world(chars.bones(body, now, falls, 0.0)?.get(head)?.pos);
    Some((at[1] - place.pos[1], fall_frame(body, now, fall.1, falls) >= chars.frames(fall.0) - 2.0))
}

/// A body that reaches the floor
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landing {
    pub who: Who,
    /// Where it lies, on the floor
    pub at: V3,
    /// The sound of its gear, none for a hostage
    pub gear: Option<&'static str>,
}

impl BodyFalls {
    /// The bodies that reach the floor at `now`: the players' and the level's characters', none that was laid where it is
    /// when the level began. None by the rules before `Sim::rainbow_deaths`.
    pub fn landings(&mut self, sim: &Sim, now: f32) -> Vec<Landing> {
        if !sim.rainbow_deaths {
            return Vec::new();
        }
        let Some(chars) = sim.characters.as_ref() else { return Vec::new() };
        let mut out = Vec::new();
        let mut look = |who: Who, body: &Npc, falls: FallClock, gear: Option<&'static str>| {
            if self.reaches(chars, who, body, now, falls) {
                out.push(Landing { who, at: [body.pos[0], body.floor, body.pos[2]], gear });
            }
        };
        for (slot, p) in sim.players.iter().enumerate() {
            if let Some(body) = sim.fallen(slot) {
                let hold = p.arms.weapon().filter(|_| p.died_holding == Held::Gun).map(|w| w.hold.as_str());
                look(Who::Player(slot), &body, 1.0.into(), Some(gear_sound(hold)));
            }
        }
        for (i, npc) in sim.npcs.iter().enumerate().filter(|(_, n)| !n.removed && n.in_play()) {
            let hold = npc.weapon.and_then(|w| chars.weapons.get(w)).map(|(_, w)| w.hold.as_str());
            look(Who::Npc(i), npc, sim.fall_clock(), (!sim.is_hostage(i)).then(|| gear_sound(hold)));
        }
        out
    }

    /// Whether the dead `body` of `who` reaches the floor at `now`, by its own pose: once for each fall
    pub fn reaches(&mut self, chars: &Characters, who: Who, body: &Npc, now: f32, falls: FallClock) -> bool {
        let NpcState::Dead { motion, start } = body.health.state else { return false };
        // A fall that is over or was heard needs no pose
        if self.seen.get(&who).is_some_and(|&(s, done)| s == start && done) {
            return false;
        }
        falling_head(chars, body, (motion, start), now, falls).is_some_and(|(head, ended)| self.lands(who, start, head, ended))
    }

    /// Whether the fall of `who`, which began at `start`, is heard now: his head is `head` over his feet, and `ended` says
    /// whether the fall is over
    pub fn lands(&mut self, who: Who, start: f32, head: f32, ended: bool) -> bool {
        let known = self.seen.get(&who).filter(|(s, _)| *s == start);
        // Seen first when he lies already he fell before we looked; else he is heard as his head comes down, once
        let done = known.map_or(ended, |&(_, done)| done);
        let lands = !done && head <= HEAD_DOWN;
        self.seen.insert(who, (start, done || lands || ended));
        lands
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gear_is_heard_by_how_the_gun_is_held() {
        for (hold, name) in [("pistol", "C_EQPS.WAV"), ("compact", "C_EQSB.WAV"), ("subgun", "C_EQSB.WAV"), ("long arm", "C_EQLG.WAV"), ("sniper", "C_EQLG.WAV")] {
            assert_eq!(gear_sound(Some(hold)), name, "{hold}");
        }
        assert_eq!(gear_sound(None), "C_EQLT.WAV");
    }

    #[test]
    fn the_floor_and_the_gear_are_heard_together_but_no_gear_on_water_or_from_a_hostage() {
        let gear = Some("C_EQPS.WAV");
        assert_eq!(sounds(Some(1), gear), ["C_BHTHRD.WAV", "C_EQPS.WAV"]);
        assert_eq!(sounds(Some(9), gear), ["C_BHWAT2.WAV"]);
        assert_eq!(sounds(Some(8), gear), ["C_BHWAT1.WAV", "C_EQPS.WAV"]);
        assert_eq!(sounds(Some(1), None), ["C_BHTHRD.WAV"]);
        // A material without a body's sound still lets the gear be heard, a floor of no material neither
        assert_eq!(sounds(Some(21), gear), ["C_EQPS.WAV"]);
        assert!(sounds(None, gear).is_empty());
    }

    #[test]
    fn a_fall_is_heard_once_as_the_head_comes_down() {
        for who in [Who::Player(0), Who::Player(3), Who::Npc(0)] {
            let mut falls = BodyFalls::default();
            assert!(!falls.lands(who, 5.0, 160.0, false));
            assert!(!falls.lands(who, 5.0, 20.5, false));
            assert!(falls.lands(who, 5.0, 20.0, false));
            assert!(!falls.lands(who, 5.0, 5.0, false) && !falls.lands(who, 5.0, 5.0, true));
            // Killed again, he is heard again
            assert!(falls.lands(who, 50.0, 10.0, false));
        }
        // One who lies there already is not heard, nor one whose head never came down
        let mut falls = BodyFalls::default();
        assert!(!falls.lands(Who::Npc(1), -1000.0, 5.0, true));
        assert!(!falls.lands(Who::Npc(2), 1.0, 90.0, false) && !falls.lands(Who::Npc(2), 1.0, 90.0, true) && !falls.lands(Who::Npc(2), 1.0, 5.0, true));
        // A long frame may see him down only once he lies
        assert!(!falls.lands(Who::Npc(3), 1.0, 90.0, false) && falls.lands(Who::Npc(3), 1.0, 5.0, true));
    }

    /// Every sound is one of the game's own files, with its line in the list of how far sounds carry
    #[test]
    fn every_sound_is_the_games_own() {
        let dir = std::path::Path::new("data/sound");
        if !dir.exists() {
            return;
        }
        let have: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_uppercase()).collect();
        let named = (0..22).filter_map(crate::stp::body_fall_sound).chain(["pistol", "compact", "sniper"].map(|h| gear_sound(Some(h)))).chain([gear_sound(None)]);
        let mut n = 0;
        for name in named {
            assert!(have.iter().any(|f| f == name), "no {name}");
            n += 1;
        }
        assert_eq!(n, 13 + 4);
    }
}
