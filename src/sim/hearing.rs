//! What terrorists hear. A sound has a kind (the original's: footsteps, a door, gunfire, an
//! explosion, an alarm, see `docs/terrorist-ai.md`) and how far it carries (`soundvol.txt`:
//! an unsuppressed gun 10000 to 12500, a suppressed one about 1000, a grenade 15000, footsteps
//! 500 to 1500). A sound reaches a terrorist along the level's rooms: straight when nothing is
//! between, else bent through the open doorways between the rooms, as far as the sound carries
//! (a shut door is a wall). Through a wall it is heard faintly, at half the reach (a guess).
//!
//! By the original's rules (`Sim::original_hearing`) a sound is a `Heard` instead: its kinds are
//! set by what made it, it carries along the portal chain only (`ear_hears`), and each listener
//! takes it by the first of its kinds (`heard`).

use super::original_ai::SlotType;
use super::terrorist::{MUFFLED, Noise};
use crate::propagation::{heard_through, spread, Graph};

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
pub fn classify(name: &str, doors: &[String], water: bool) -> Noise {
    let lower = name.to_ascii_lowercase();
    if doors.iter().any(|d| d.eq_ignore_ascii_case(name)) {
        Noise::Door
    } else if water && [super::small_sounds::WATER_IN, super::small_sounds::WATER_OUT].iter().any(|w| w.eq_ignore_ascii_case(name)) {
        Noise::Footstep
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

/// The original's kinds of sound, in the order its trigger words name them: what made a sound
/// sets them, and the first one set says how a listener takes it (`heard`). The bit of a kind in a
/// set of kinds is its index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Environment,
    Alarm,
    BulletHit,
    Combat,
    Door,
    Explosion,
    Footstep,
    Gunfire,
    Speech,
    /// A fall's landing, taken as Combat
    Landing,
}

impl Kind {
    pub const ALL: [Kind; 10] = [Kind::Environment, Kind::Alarm, Kind::BulletHit, Kind::Combat, Kind::Door, Kind::Explosion, Kind::Footstep, Kind::Gunfire, Kind::Speech, Kind::Landing];

    /// Its bit in a set of kinds
    pub const fn bit(self) -> u16 {
        1 << self as u16
    }

    /// The first kind of a set, which the listener goes by
    pub fn first(kinds: u16) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| kinds & k.bit() != 0)
    }

    /// The bit a trigger plan's `Sound <kind>` word asks for: the kind it names alone (`Combat` is
    /// only Combat: weapon handling, a grenade's bounce); a fall's landing is named by no word
    pub fn named(word: &str) -> u16 {
        Kind::ALL[..9].iter().find(|k| format!("{k:?}").eq_ignore_ascii_case(word)).map_or(0, |k| k.bit())
    }
}

/// Whose a sound is: the kind of character that made it, or the world's (a grenade's)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Operative,
    Terrorist,
    Hostage,
    World,
}

/// A sound as the original's ears take it: where it is, the range it is heard over (its line in
/// `soundvol.txt`, or the one its maker gives it), its kinds, whose it is, and the character that
/// made it, whose own ears leave it out
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub at: V3,
    pub min: f32,
    pub max: f32,
    pub kinds: u16,
    pub side: Side,
    pub by: Option<usize>,
}

/// The range of a gunshot whose sound has no line in `soundvol.txt`: the original's
pub const GUN_RANGE: (f32, f32) = (1000.0, 10000.0);
/// The range a door's noise has before the door sound's own line: the original's
pub const DOOR_RANGE: (f32, f32) = (300.0, 1000.0);
/// The range of a voice with no line: the original's speech range
pub const SPEECH_RANGE: (f32, f32) = (300.0, 3000.0);
/// The range any other sound with no line keeps: the original's default for a sound's source
pub const SOURCE_RANGE: (f32, f32) = (500.0, 2000.0);
/// The near range of a step: the original's
pub const STEP_NEAR: f32 = 300.0;
/// Within this of a listener, gunfire and an explosion are a threat of level 3, else 2 (the
/// original's); from another room the distance counts twice
pub const NEAR_LOUD: f32 = 1500.0;
/// The same for a bullet's impact, weapon handling and a grenade's bounce
pub const NEAR_HIT: f32 = 750.0;

/// What a listener of `listener`'s side makes of a sound of `kind` (the first of its kinds), by
/// the original's table: none, or how aware it makes the listener's team (1 or 2) and the threat
/// slot it writes, if one (its type and level). `enemy` says the sound is of the side the
/// listener hears as an enemy's; `d2` is the squared distance to it, counted four times when
/// `other_room`. A sound heard only `faint` (through a wall, by `Rules::hear_through_walls`)
/// makes it less aware and is a lesser threat, as the original's own faint column has it.
pub fn heard(kind: Kind, listener: Side, enemy: bool, d2: f32, other_room: bool, faint: bool) -> Option<(u8, Option<(SlotType, u8)>)> {
    let d2 = if other_room { 4.0 * d2 } else { d2 };
    let within = |r: f32| d2 < r * r;
    let alert = if faint { 1 } else { 2 };
    let operative = listener == Side::Operative;
    match kind {
        Kind::Environment | Kind::Speech => None,
        // No maker of an alarm is known in the original; ours is the radio call's (`Tally::alarm`)
        Kind::Alarm => Some((2, None)),
        Kind::BulletHit => Some((alert, Some((SlotType::Hint, if !faint && within(NEAR_HIT) { 3 } else { 2 })))),
        Kind::Combat | Kind::Landing if operative => None,
        Kind::Combat | Kind::Landing => Some((alert, Some((SlotType::Heard, if within(NEAR_HIT) { 3 } else { 2 })))),
        Kind::Door if !enemy => None,
        Kind::Door => Some((1, Some((SlotType::Heard, 1)))),
        Kind::Explosion if operative => None,
        Kind::Explosion => Some((alert, Some((SlotType::Heard, if within(NEAR_LOUD) { 3 } else { 2 })))),
        Kind::Footstep if !enemy => None,
        Kind::Footstep => Some((1, Some((SlotType::Heard, if faint { 1 } else { 2 })))),
        Kind::Gunfire => Some((alert, enemy.then_some((SlotType::Heard, if within(NEAR_LOUD) { 3 } else { 2 })))),
    }
}

/// Whether a sound `h` in room `h_room` reaches an ear at `ear` in room `ear_room`: along the
/// rooms from its own, through the portals (see `propagation::spread`). Within what is left of its
/// range it is heard clearly; it never goes through a wall.
pub fn ear_hears(graph: &Graph, closed: &dyn Fn(usize) -> bool, h: &Heard, h_room: u32, ear: V3, ear_room: u32) -> bool {
    let sources = spread(graph, h.at, h_room, h.min, h.max, 1.0, closed);
    heard_through(&sources, ear, ear_room).is_some()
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
    fn the_kinds_a_trigger_names_are_the_original_kinds_and_combat_is_combat_alone() {
        assert_eq!(Kind::named("Gunfire"), Kind::Gunfire.bit());
        assert_eq!(Kind::named("combat"), Kind::Combat.bit());
        assert_eq!(Kind::named("BulletHit"), 1 << 2);
        assert_eq!(Kind::named("Speech"), 1 << 8);
        assert_eq!((Kind::named("Landing"), Kind::named("Nothing")), (0, 0));
        // The first kind set is the one a listener goes by: the player's reload is the world's own
        assert_eq!(Kind::first(Kind::Environment.bit() | Kind::Combat.bit() | Kind::Footstep.bit()), Some(Kind::Environment));
        assert_eq!(Kind::first(Kind::Landing.bit()), Some(Kind::Landing));
        assert_eq!(Kind::first(0), None);
    }

    #[test]
    fn the_table_gives_each_kind_its_alert_and_slot() {
        use Side::*;
        let t = |kind, listener, enemy, d: f32, other_room| heard(kind, listener, enemy, d * d, other_room, false);
        // Gunfire: every hearer is alerted; only an enemy's is a threat, 3 within 1500, from another
        // room counted twice as far: the measured 535 units across rooms is 3, 800 across is 2
        assert_eq!(t(Kind::Gunfire, Terrorist, false, 500.0, false), Some((2, None)));
        assert_eq!(t(Kind::Gunfire, Terrorist, true, 1400.0, false), Some((2, Some((SlotType::Heard, 3)))));
        assert_eq!(t(Kind::Gunfire, Terrorist, true, 1600.0, false), Some((2, Some((SlotType::Heard, 2)))));
        assert_eq!(t(Kind::Gunfire, Terrorist, true, 535.0, true), Some((2, Some((SlotType::Heard, 3)))));
        assert_eq!(t(Kind::Gunfire, Terrorist, true, 800.0, true), Some((2, Some((SlotType::Heard, 2)))));
        // A bullet's impact: everyone, a hint, 3 within 750
        assert_eq!(t(Kind::BulletHit, Terrorist, false, 700.0, false), Some((2, Some((SlotType::Hint, 3)))));
        assert_eq!(t(Kind::BulletHit, Operative, false, 800.0, false), Some((2, Some((SlotType::Hint, 2)))));
        // Weapon handling and a landing: not operatives, any side, 3 within 750
        assert_eq!(t(Kind::Combat, Terrorist, false, 700.0, false), Some((2, Some((SlotType::Heard, 3)))));
        assert_eq!(t(Kind::Landing, Terrorist, false, 400.0, true), Some((2, Some((SlotType::Heard, 2)))));
        assert_eq!(t(Kind::Combat, Operative, true, 100.0, false), None);
        // A door and a step: the enemy's only, 1 and 2
        assert_eq!(t(Kind::Door, Terrorist, true, 100.0, false), Some((1, Some((SlotType::Heard, 1)))));
        assert_eq!(t(Kind::Door, Terrorist, false, 100.0, false), None);
        assert_eq!(t(Kind::Footstep, Terrorist, true, 100.0, false), Some((1, Some((SlotType::Heard, 2)))));
        assert_eq!(t(Kind::Footstep, Hostage, false, 100.0, false), None);
        // A blast: not operatives, 3 within 1500
        assert_eq!(t(Kind::Explosion, Terrorist, false, 1400.0, false), Some((2, Some((SlotType::Heard, 3)))));
        assert_eq!(t(Kind::Explosion, Operative, true, 100.0, false), None);
        // The world's own noise and speech: nobody
        assert_eq!((t(Kind::Environment, Terrorist, true, 1.0, false), t(Kind::Speech, Terrorist, true, 1.0, false)), (None, None));
        // Faint (through a wall, our setting): less aware, a lesser step and impact
        assert_eq!(heard(Kind::Gunfire, Terrorist, true, 100.0, false, true), Some((1, Some((SlotType::Heard, 3)))));
        assert_eq!(heard(Kind::BulletHit, Terrorist, true, 100.0, false, true), Some((1, Some((SlotType::Hint, 2)))));
        assert_eq!(heard(Kind::Footstep, Terrorist, true, 100.0, false, true), Some((1, Some((SlotType::Heard, 1)))));
    }

    #[test]
    fn a_door_carries_its_soundvol_line_and_without_one_300_to_1000() {
        let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
        sim.original_hearing = true;
        sim.ranges.insert("e_dwodop.wav".to_string(), (300.0, 600.0));
        sim.emit_door("E_DWODOP.WAV", [1.0, 2.0, 3.0], crate::sim::SoundBy::Player(0));
        sim.emit_door("C_NOLINE.WAV", [1.0, 2.0, 3.0], crate::sim::SoundBy::Npc(0));
        sim.emit_door("none", [1.0, 2.0, 3.0], crate::sim::SoundBy::Player(0));
        let got: Vec<(f32, f32, u16, Side, Option<usize>)> = sim.heard.iter().map(|h| (h.min, h.max, h.kinds, h.side, h.by)).collect();
        assert_eq!(got, [(300.0, 600.0, Kind::Door.bit(), Side::Operative, None), (300.0, 1000.0, Kind::Door.bit(), Side::Terrorist, Some(0))]);
        // Nothing without the rule
        sim.heard.clear();
        sim.original_hearing = false;
        sim.emit_door("E_DWODOP.WAV", [1.0, 2.0, 3.0], crate::sim::SoundBy::Player(0));
        assert!(sim.heard.is_empty());
    }

    /// Rooms 1 to 6 in a row along x, a doorway of 100 by 200 between room n and n + 1 at
    /// x = n * 1000, named `names`
    fn row(names: &[&str]) -> Graph {
        Graph::new(names.iter().enumerate().map(|(i, n)| {
            let x = (i as f32 + 1.0) * 1000.0;
            crate::propagation::Portal::new(n, [i as u32 + 1, i as u32 + 2], vec![[x, 0.0, -50.0], [x, 0.0, 50.0], [x, 200.0, 50.0], [x, 200.0, -50.0]])
        }).collect())
    }

    fn shot(at: V3, max: f32) -> Heard {
        Heard { at, min: 300.0, max, kinds: Kind::Gunfire.bit(), side: Side::Operative, by: None }
    }

    #[test]
    fn a_shut_door_keeps_two_thirds_of_what_is_left() {
        let g = row(&["pd1_2"]);
        // 100 to the doorway, so 1900 of 2000 is left past it, or 1273 through it shut
        let h = shot([900.0, 100.0, 0.0], 2000.0);
        let (open, shut) = (|_: usize| false, |_: usize| true);
        let at = |d: f32| [1000.0 + d, 100.0, 0.0];
        assert!(ear_hears(&g, &open, &h, 1, at(1800.0), 2));
        assert!(ear_hears(&g, &shut, &h, 1, at(1250.0), 2));
        assert!(!ear_hears(&g, &shut, &h, 1, at(1300.0), 2));
        // An always-open doorway (an `o` in its name) is open even with a door said to be shut
        assert!(ear_hears(&row(&["pdo1_2"]), &shut, &h, 1, at(1800.0), 2));
    }

    #[test]
    fn a_far_shot_with_no_way_round_is_heard_through_the_last_doorway_it_reached() {
        // Room 6 is five doorways off, past the four a sound is followed through
        let g = row(&["p", "p", "p", "p", "p"]);
        let ear = [5500.0, 100.0, 0.0];
        // A gunshot carries over 5100: heard there all the same, within its first range
        assert!(ear_hears(&g, &|_| false, &shot([900.0, 100.0, 0.0], 10_000.0), 1, ear, 6));
        // A sound that carries no further than 5100 is not
        assert!(!ear_hears(&g, &|_| false, &shot([900.0, 100.0, 0.0], 5_000.0), 1, ear, 6));
        // Nor is the gunshot beyond its first range
        assert!(!ear_hears(&g, &|_| false, &shot([900.0, 100.0, 0.0], 4_500.0), 1, ear, 6));
    }

    // A loud sound in a room next door that no doorway leads to is not heard by the original's
    // rules, though ours hear it faintly through the wall
    #[test]
    fn no_sound_goes_through_a_wall_only_along_the_rooms() {
        if !std::path::Path::new("data/map/rm06/rm06.map").exists() {
            return;
        }
        let setup = crate::net::proto::Setup { map: "data/map/rm06/rm06.map".to_string(), ..crate::net::lab::demo_setup() };
        let sim = crate::net::setup::build_sim(&setup).unwrap();
        let graph = Graph::of_map(&sim.level);
        let open = |_: usize| false;
        let numbers: Vec<u32> = (0..sim.level.rooms().rooms.len()).filter_map(|i| sim.visibility.number_of(i)).collect();
        let (mut walls, mut along) = (0, 0);
        for &a in &numbers {
            for &b in &numbers {
                let (Some(ear), Some(at)) = (sim.visibility.center(a), sim.visibility.center(b)) else { continue };
                let d = super::super::dist3(ear, at);
                if a == b || !(200.0..2000.0).contains(&d) {
                    continue;
                }
                let h = shot(at, 2.0 * d);
                let reached = spread(&graph, at, b, h.min, h.max, 1.0, &open).iter().any(|s| s.room == a);
                let hears = ear_hears(&graph, &open, &h, b, ear, a);
                if reached {
                    along += hears as usize;
                    continue;
                }
                // No way along the rooms within its range: not heard, where ours hears it through the wall
                assert!(!hears, "rooms {b} to {a}, {d} apart");
                let ours = sim.carried(Noise::Sound, at, h.max, &[b], ear, &[a]);
                walls += ours.is_some_and(|c| c.faint) as usize;
            }
        }
        assert!(walls > 0 && along > 0, "{walls} through walls, {along} along the rooms");
    }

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
        assert_eq!(classify("c_drwood.wav", &doors, true), Noise::Door);
        assert_eq!(classify("C_GRFRAG.WAV", &doors, true), Noise::Blast);
        assert_eq!(classify("C_GRFLSH.WAV", &doors, true), Noise::Blast);
        assert_eq!(classify("C_AK47S.WAV", &doors, true), Noise::Sound);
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
        let numbers: Vec<u32> = (0..sim.level.rooms().rooms.len()).filter_map(|i| sim.visibility.number_of(i)).collect();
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
        let numbers: Vec<u32> = (0..sim.level.rooms().rooms.len()).filter_map(|i| sim.visibility.number_of(i)).collect();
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
