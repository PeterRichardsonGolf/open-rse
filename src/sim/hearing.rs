//! What terrorists hear. A sound has a kind (the original's: footsteps, a door, gunfire, an
//! explosion, an alarm, see `docs/terrorist-ai.md`) and how far it carries (`soundvol.txt`:
//! an unsuppressed gun 10000 to 12500, a suppressed one about 1000, a grenade 15000, footsteps
//! 500 to 1500). A sound reaches a terrorist along the level's rooms: straight when nothing is
//! between, else bent through the open doorways between the rooms, as far as the sound carries
//! (a shut door is a wall). Through a wall it is heard faintly, at half the reach (a guess).

use super::terrorist::{MUFFLED, Noise};

type V3 = [f32; 3];

/// How far a door's noise carries, in units (ours: `soundvol.txt` has none for doors; it is as far as
/// a heavily equipped operative's walking footsteps, `F_TWHEQ`)
pub const DOOR_REACH: f32 = 1200.0;
/// A sound that carries this far is gunfire or a blast; it is what makes a terrorist aware,
/// not only suspicious
pub const LOUD: f32 = 5000.0;

/// The kinds of sound a mission's trigger plans name (`Trigger Sound Gunfire`), as bits of what a
/// team has heard
pub mod kind {
    pub const FOOTSTEP: u8 = 1;
    pub const GUNFIRE: u8 = 2;
    pub const EXPLOSION: u8 = 4;
    pub const DOOR: u8 = 8;
    pub const ALARM: u8 = 16;
    pub const BULLET_HIT: u8 = 32;
    pub const ENVIRONMENT: u8 = 64;

    /// The bits a `Trigger Sound` word asks for: `Combat` is any of gunfire, a blast and a
    /// bullet striking
    pub fn named(word: &str) -> u8 {
        match word.to_ascii_lowercase().as_str() {
            "footstep" => FOOTSTEP,
            "gunfire" => GUNFIRE,
            "explosion" => EXPLOSION,
            "door" => DOOR,
            "alarm" => ALARM,
            "bullethit" => BULLET_HIT,
            "environment" => ENVIRONMENT,
            "combat" => GUNFIRE | EXPLOSION | BULLET_HIT,
            _ => 0,
        }
    }
}

/// The kind of noise a sound the game made is: a door's (by the names the level's doors make),
/// a blast (the grenades' bangs), or any other, which is gunfire when it carries `LOUD`
pub fn classify(name: &str, doors: &[String]) -> Noise {
    let lower = name.to_ascii_lowercase();
    if doors.iter().any(|d| d.eq_ignore_ascii_case(name)) {
        Noise::Door
    } else if ["c_grfrag", "c_grflsh", "c_gren."].iter().any(|b| lower.starts_with(b)) {
        Noise::Blast
    } else {
        Noise::Sound
    }
}

/// How far a noise carries: its sound's reach, or a door's
pub fn reach(noise: Noise, from_sound: f32) -> f32 {
    match noise {
        Noise::Door if from_sound <= 0.0 => DOOR_REACH,
        _ => from_sound,
    }
}

/// What a terrorist makes of the kind: the sound bit it sets
pub fn bit(noise: Noise, reach: f32) -> u8 {
    match noise {
        Noise::Footstep => kind::FOOTSTEP,
        Noise::Door => kind::DOOR,
        Noise::Blast => kind::EXPLOSION,
        Noise::Sound if reach >= LOUD => kind::GUNFIRE,
        Noise::Sound => 0,
    }
}

/// How a noise got to a listener
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Carried {
    /// Through a wall, not along the rooms
    pub faint: bool,
    /// How far it travelled: straight, or round the corners of the doorways it went through
    pub far: f32,
}

impl super::Sim {
    /// Whether a noise at `at` (in the rooms `at_rooms`) that carries `reach` units reaches a
    /// listener whose ears are at `ear` (in `rooms`), and how. It goes straight when nothing
    /// stands between; otherwise round corners through the open doorways between the rooms; failing
    /// that through the walls at half the reach (footsteps and doors do not go through walls).
    pub(super) fn carried(&self, noise: Noise, at: V3, reach: f32, at_rooms: &[u32], ear: V3, rooms: &[u32]) -> Option<Carried> {
        let d = super::dist3(ear, at);
        let across = ((at[0] - ear[0]).powi(2) + (at[2] - ear[2]).powi(2)).sqrt();
        // Not its own, and not out of reach
        if across <= 60.0 || d > reach {
            return None;
        }
        let along = if self.line_clear(ear, rooms, at, at_rooms) {
            Some(d)
        } else {
            self.visibility.path(ear, rooms, at, at_rooms, &self.blocked_portals)
                .map(|way| way.iter().fold((ear, 0.0), |(p, sum), &q| (q, sum + super::dist3(p, q))).1)
        };
        match along {
            Some(far) if far <= reach => Some(Carried { faint: false, far }),
            _ if matches!(noise, Noise::Sound | Noise::Blast) && d <= reach * MUFFLED => Some(Carried { faint: true, far: d }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kinds_a_trigger_names_are_the_bits_the_terrorists_set() {
        assert_eq!(kind::named("Gunfire"), kind::GUNFIRE);
        assert_eq!(kind::named("combat"), kind::GUNFIRE | kind::EXPLOSION | kind::BULLET_HIT);
        assert_eq!(kind::named("Alarm"), kind::ALARM);
        assert_eq!(kind::named("Nothing"), 0);
    }

    #[test]
    fn a_sound_is_a_doors_a_blasts_or_gunfire_by_its_name_and_reach() {
        let doors = vec!["C_DRWOOD.WAV".to_string()];
        assert_eq!(classify("c_drwood.wav", &doors), Noise::Door);
        assert_eq!(classify("C_GRFRAG.WAV", &doors), Noise::Blast);
        assert_eq!(classify("C_GRFLSH.WAV", &doors), Noise::Blast);
        assert_eq!(classify("C_AK47S.WAV", &doors), Noise::Sound);
        assert_eq!(bit(Noise::Sound, 10000.0), kind::GUNFIRE);
        assert_eq!(bit(Noise::Sound, 1000.0), 0, "a suppressed gun is no gunfire");
        assert_eq!(reach(Noise::Door, 0.0), DOOR_REACH);
        assert_eq!(reach(Noise::Sound, 800.0), 800.0);
    }

    // A sound reaches a room next door along its open doorway as far as it carries; with the door shut
    // it is a wall, through which only a loud sound is heard, faintly, and half as far: not a step or
    // a door's noise
    #[test]
    fn a_sound_goes_through_an_open_doorway_but_through_a_shut_one_only_half_as_far() {
        if !std::path::Path::new("data/map/rm06/rm06.map").exists() {
            return;
        }
        let setup = crate::net::proto::Setup { map: "data/map/rm06/rm06.map".to_string(), ..crate::net::lab::demo_setup() };
        let mut sim = crate::net::setup::build_sim(&setup).unwrap();
        let numbers: Vec<u32> = (0..sim.level.rooms.rooms.len()).filter_map(|i| sim.visibility.number_of(i)).collect();
        let (mut checked, mut tried) = (0, 0);
        for &a in &numbers {
            for (_, b, _) in sim.visibility.doorways_of(a) {
                let (Some(ear), Some(at)) = (sim.visibility.center(a), sim.visibility.center(b)) else { continue };
                let d = super::super::dist3(ear, at);
                if !(200.0..3000.0).contains(&d) {
                    continue;
                }
                tried += 1;
                let (here, there) = (vec![a], vec![b]);
                let reach = 1.5 * d;
                if !sim.carried(Noise::Sound, at, reach, &there, ear, &here).is_some_and(|c| !c.faint) {
                    continue;
                }
                // Shut every doorway between the rooms: a wall
                let doors: Vec<usize> = sim.visibility.doorways_of(a).into_iter().filter(|d| d.1 == b).map(|d| d.0).collect();
                for &p in &doors {
                    sim.blocked_portals[p] = true;
                }
                let no_way_round = sim.visibility.path(ear, &here, at, &there, &sim.blocked_portals);
                let shut = sim.carried(Noise::Sound, at, reach, &there, ear, &here);
                let shut_near = sim.carried(Noise::Sound, at, 3.0 * d, &there, ear, &here);
                let shut_step = sim.carried(Noise::Footstep, at, 3.0 * d, &there, ear, &here);
                let shut_door = sim.carried(Noise::Door, at, 3.0 * d, &there, ear, &here);
                for &p in &doors {
                    sim.blocked_portals[p] = false;
                }
                if shut.is_some() || no_way_round.is_some() {
                    // Another way round between them
                    continue;
                }
                assert!(shut_near.is_some_and(|c| c.faint), "a loud sound at half its reach is heard faintly through the wall");
                assert_eq!((shut_step, shut_door), (None, None), "steps and doors do not go through walls");
                checked += 1;
            }
        }
        assert!(checked > 0, "{tried} pairs of rooms tried");
    }

    // Round a corner: a sound is heard along the doorways when the way round is no longer than it
    // carries, and not when it is
    #[test]
    fn a_sound_bends_through_doorways_only_as_far_as_its_reach() {
        if !std::path::Path::new("data/map/rm06/rm06.map").exists() {
            return;
        }
        let setup = crate::net::proto::Setup { map: "data/map/rm06/rm06.map".to_string(), ..crate::net::lab::demo_setup() };
        let sim = crate::net::setup::build_sim(&setup).unwrap();
        let numbers: Vec<u32> = (0..sim.level.rooms.rooms.len()).filter_map(|i| sim.visibility.number_of(i)).collect();
        let mut bent = 0;
        for &a in &numbers {
            for (_, b, _) in sim.visibility.doorways_of(a) {
                let (Some(ear), Some(at)) = (sim.visibility.center(a), sim.visibility.center(b)) else { continue };
                let d = super::super::dist3(ear, at);
                if !(200.0..3000.0).contains(&d) {
                    continue;
                }
                let (here, there) = (vec![a], vec![b]);
                // Only where the straight line is blocked, so that the sound has to go round
                if sim.line_clear(ear, &here, at, &there) {
                    continue;
                }
                let Some(way) = sim.visibility.path(ear, &here, at, &there, &sim.blocked_portals) else { continue };
                let far: f32 = way.iter().fold((ear, 0.0), |(p, sum), &q| (q, sum + super::super::dist3(p, q))).1;
                if far <= d * 1.02 {
                    continue;
                }
                // Within `far` it is heard clear, however it got there; a little short of it, it is not
                // heard along the rooms at all (a door's noise goes through no wall)
                let near = sim.carried(Noise::Door, at, far + 1.0, &there, ear, &here);
                assert!(near.is_some_and(|c| !c.faint), "{near:?} at {far} (straight {d})");
                let short = sim.carried(Noise::Door, at, far - 1.0, &there, ear, &here);
                assert!(short.is_none(), "{short:?} at {far} (straight {d})");
                bent += 1;
            }
        }
        assert!(bent > 0, "no pair of rooms with a bent way between them");
    }
}
