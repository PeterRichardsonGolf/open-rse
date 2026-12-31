//! The noise of a man's own gear, and the rustle of grass and brush as he wades through it: what the human listening
//! hears beside the footsteps. Operatives make the gear noise, the player's man included; every man but a hostage
//! rustles. Sound only: the dice are this module's own, nothing of the sim is read but where the men are and what they
//! carry, and no terrorist or operative hears any of it.

use std::collections::HashMap;

use crate::body_fall::Who;
use crate::footsteps::Stride;
use crate::equipment::{ChargeKind, ItemKind};
use crate::gfcm::Armor;
use crate::sim::characters::Gait;
use crate::sim::{dequantize, Sim};
use crate::stp::Pace;

type V3 = [f32; 3];

/// A man as the rolls see him now
#[derive(Clone, Debug, PartialEq)]
pub struct Man {
    pub who: Who,
    pub at: V3,
    pub on_ground: bool,
    /// The way he faces on the floor, degrees: ahead is (sin, cos) in x and z
    pub facing: f32,
    pub pace: Pace,
    pub moving: bool,
    pub running: bool,
    pub crouched: bool,
    pub ladder: bool,
    /// Whether he makes the gear noise; else only the rustle
    pub operative: bool,
    pub kit: Kit,
    /// The material of the floor under him (see `stp`)
    pub material: Option<u32>,
}

/// What of a man's state and kit goes into a roll
#[derive(Clone, Debug, PartialEq)]
pub struct Kit {
    pub stealth: i32,
    pub chest: Armor,
    /// His first gun's hold and reload class (`weapon::Weapon`), whether or not it is in his hand
    pub primary: Option<(String, String)>,
    pub zoomed: bool,
    pub wounded: bool,
    /// Charges and mines left, the breaching charges among them
    pub charges: u32,
    /// Breaching charges left
    pub breaching: u32,
}

impl Default for Kit {
    fn default() -> Kit {
        Kit { stealth: crate::actor::DEFAULT_SKILL as i32, chest: Armor::Standard, primary: None, zoomed: false, wounded: false, charges: 0, breaching: 0 }
    }
}

/// Which way he goes, against the way he faces
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Way {
    pub side: bool,
    pub back: bool,
}

/// A sound to play where the man is
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub who: Who,
    pub name: String,
    pub at: V3,
    pub priority: Option<u8>,
}

/// A plant of his foot: each sound has its own count of them, drawn anew from 5 to 15
pub(crate) const STEPS: (i32, i32) = (5, 15);
/// The priority of the gear noise on the man's gear emitter
pub(crate) const GEAR_PRIORITY: u8 = 4;
/// The materials that rustle (see `stp`)
pub(crate) const GRASS: u32 = 6;
pub(crate) const BRUSH: u32 = 7;
/// The least a player moves in a second to be walking, as the footsteps have it
const MOVING: f32 = 30.0;

/// What the two rolls share: the run, the chest armour, the first gun, the zoom, the wound and the Stealth
fn total(roll: i32, man: &Man, chest_heavy: i32) -> i32 {
    let k = &man.kit;
    let mut t = roll + if man.running { 10 } else { -5 };
    t += match k.chest {
        Armor::Light => -10,
        Armor::Standard => 0,
        Armor::Heavy => chest_heavy,
    };
    t += match &k.primary {
        // A subgun's hold, and any hold word the game does not know
        Some((hold, _)) if !matches!(hold.to_ascii_lowercase().as_str(), "pistol" | "compact" | "long arm" | "sniper" | "none") => 3,
        Some((_, reload)) if reload.eq_ignore_ascii_case("shotgun") => 6,
        _ => 0,
    };
    t += if k.zoomed { 20 } else { 0 };
    t += if k.wounded { 15 } else { 0 };
    t - k.stealth
}

/// What the gear roll adds to a roll of 1 to 100, his Stealth taken off
pub fn gear_total(roll: i32, man: &Man, way: Way) -> i32 {
    total(roll, man, 35) + 10 * man.kit.charges as i32 + if way.side { 10 } else { 0 } + if way.back { 20 } else { 0 } + if man.ladder { 20 } else { 0 }
}

/// The same for the rustle
pub fn rustle_total(roll: i32, man: &Man, way: Way) -> i32 {
    total(roll, man, 15) + 10 * man.kit.breaching as i32 + if way.side { 5 } else { 0 } + if way.back { 10 } else { 0 }
}

/// The gear's sound for a total: none under 0; `digit` 1 to 3
pub fn gear_name(total: i32, running: bool, digit: i32) -> Option<String> {
    let kind = match total {
        ..0 => return None,
        0..10 => "INT",
        10..25 => "LEQ",
        _ => "HEQ",
    };
    let gait = if running { 'R' } else { 'W' };
    Some(format!("F_T{gait}{kind}{digit}.WAV"))
}

/// The rustle's sound in grass or brush; `digit` 1 to 3
pub(crate) fn rustle_name(material: u32, digit: i32) -> String {
    format!("F_{}{digit}.WAV", if material == GRASS { "LEAVE" } else { "TWIG" })
}

/// The man in slot `slot` as the rolls see him, with his operative's Stealth and the floor under him
pub(crate) fn player_man(sim: &Sim, slot: usize, stealth: i32, material: Option<u32>) -> Man {
    let p = &sim.players[slot];
    let (mut charges, mut breaching) = (0, 0);
    if let Some(l) = sim.gadgets.loadout_of(slot) {
        for item in &l.items {
            if let ItemKind::Charge(kind) = item.def.kind {
                charges += item.left;
                if kind == ChargeKind::Breaching {
                    breaching += item.left;
                }
            }
        }
    }
    Man {
        who: Who::Player(slot),
        at: p.player.pos,
        on_ground: p.player.on_ground,
        facing: -dequantize(p.look.0),
        // A creep at the stick's light push counts as the walk it is a share of, as the footsteps have it
        pace: Pace::of_speed(p.moved_speed / p.walk_share, p.player.crouched),
        moving: p.moved_speed >= MOVING,
        running: p.running,
        crouched: p.player.crouched,
        ladder: p.ladder.is_some(),
        operative: true,
        kit: Kit {
            stealth,
            chest: p.armor.chest,
            primary: p.arms.held.first().map(|h| (h.weapon.hold.clone(), h.weapon.reload_class.clone())),
            zoomed: sim.magnification(slot) > 1.0,
            wounded: p.wounds > 0,
            charges,
            breaching,
        },
        material,
    }
}

/// Which way the step (`dx`, `dz`) goes for a man facing `facing`: the eight ways of the move keys, told apart halfway
/// between them
pub(crate) fn way(dx: f32, dz: f32, facing: f32) -> Way {
    let (sin, cos) = facing.to_radians().sin_cos();
    let edge = dx.hypot(dz) * 22.5f32.to_radians().sin();
    Way { side: (dx * cos - dz * sin).abs() > edge, back: dx * sin + dz * cos < -edge }
}

/// The men of the game whose kit is heard: every operative and every terrorist up, no hostage. `stealth` is that of the
/// operative in a slot, `material` what the floor under a point is made of
pub fn men(sim: &Sim, stealth: &dyn Fn(usize) -> i32, material: &dyn Fn(Who, V3) -> Option<u32>) -> Vec<Man> {
    let mut out = Vec::new();
    for (slot, _) in sim.players.iter().enumerate().filter(|(_, p)| p.active && p.respawn_at.is_none()) {
        let at = sim.players[slot].player.pos;
        out.push(player_man(sim, slot, stealth(slot), material(Who::Player(slot), at)));
    }
    // The terrorists up: a hostage is heard neither way
    for (i, n) in sim.npcs.iter().enumerate().filter(|(i, n)| n.terrorist && !n.removed && n.in_play() && !n.health.is_dead() && !sim.is_hostage(*i)) {
        let at = [n.pos[0], n.floor, n.pos[2]];
        let weapon = n.weapon.and_then(|w| sim.characters.as_ref()?.weapons.get(w)).map(|(_, w)| (w.hold.clone(), w.reload_class.clone()));
        out.push(Man {
            who: Who::Npc(i),
            at,
            on_ground: true,
            facing: n.yaw,
            pace: match n.gait {
                Gait::Creep => Pace::Creep,
                Gait::Walk => Pace::Walk,
                Gait::Run => Pace::Run,
            },
            moving: n.walking,
            running: n.walking && n.gait == Gait::Run,
            crouched: false,
            ladder: n.ladder.is_some(),
            operative: false,
            kit: Kit { stealth: n.stealth as i32, chest: n.armor.chest, primary: weapon, zoomed: false, wounded: n.health.wounds > 0, charges: 0, breaching: 0 },
            material: material(Who::Npc(i), at),
        });
    }
    out
}

/// What is remembered of a man from frame to frame
#[derive(Clone)]
struct State {
    stride: Stride,
    last: V3,
    way: Way,
    /// Whether he has been seen to go anywhere, so that `way` is his
    gone: bool,
    /// His pace: moving, running, the way; and whether he crouched
    pace: Option<(bool, bool, Way, bool)>,
    gear_steps: i32,
    /// The steps to the next rustle, while on grass or brush
    rustle_steps: i32,
    /// The material of the grass or brush he is in
    brush: Option<u32>,
    /// Until when the gear sound and the rustle play
    gear_until: f32,
    rustle_until: f32,
}

#[derive(Clone)]
pub struct GearNoise {
    men: HashMap<Who, State>,
    /// This module's own dice
    seed: u64,
    last: f32,
}

impl Default for GearNoise {
    fn default() -> GearNoise {
        GearNoise { men: HashMap::new(), seed: 0x9E37_79B9_7F4A_7C15, last: 0.0 }
    }
}

impl GearNoise {
    /// The sounds of this frame, at game time `now`; `length` says how long a file plays
    pub fn frame(&mut self, men: &[Man], now: f32, length: &mut dyn FnMut(&str) -> f32) -> Vec<Cue> {
        let mut seed = self.seed;
        let cues = self.frame_with(men, now, length, &mut |lo, hi| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            lo + (seed % (hi - lo + 1) as u64) as i32
        });
        self.seed = seed;
        cues
    }

    /// The same with the dice given: `draw(lo, hi)` gives a whole number from `lo` to `hi`
    pub fn frame_with(&mut self, men: &[Man], now: f32, length: &mut dyn FnMut(&str) -> f32, draw: &mut dyn FnMut(i32, i32) -> i32) -> Vec<Cue> {
        // A clock that goes back is another mission
        if now < self.last {
            self.men.clear();
        }
        self.last = now;
        self.men.retain(|who, _| men.iter().any(|m| m.who == *who));
        let mut cues = Vec::new();
        for man in men {
            let s = self.men.entry(man.who).or_insert_with(|| State {
                stride: Stride::default(), last: man.at, way: Way::default(), gone: false, pace: None, gear_steps: draw(STEPS.0, STEPS.1), rustle_steps: 0, brush: None,
                gear_until: 0.0, rustle_until: 0.0,
            });
            let (dx, dz) = (man.at[0] - s.last[0], man.at[2] - s.last[2]);
            s.last = man.at;
            if man.moving && dx.hypot(dz) > 0.0 {
                s.way = way(dx, dz, man.facing);
                s.gone = true;
            }
            // Grass and brush: entering them from any other floor starts the count
            match man.material {
                Some(m @ (GRASS | BRUSH)) => {
                    if s.brush.is_none() {
                        s.rustle_steps = draw(STEPS.0, STEPS.1);
                    }
                    s.brush = Some(m);
                }
                Some(_) => s.brush = None,
                None => {}
            }
            if s.stride.advance(man.at, man.pace, man.on_ground) {
                s.gear_steps -= 1;
                if s.brush.is_some() {
                    s.rustle_steps -= 1;
                }
            }
            let mut changed = false;
            if s.gone || !man.moving {
                let pace = (man.moving, man.moving && man.running, if man.moving { s.way } else { Way::default() }, man.crouched);
                changed = s.pace.replace(pace).is_some_and(|was| was != pace);
            }
            let way = if man.moving { s.way } else { Way::default() };
            let mut sounded = false;
            if man.operative && (changed || s.gear_steps <= 0) {
                s.gear_steps = draw(STEPS.0, STEPS.1);
                let total = gear_total(draw(1, 100), man, way);
                if total >= 0
                    && let Some(name) = gear_name(total, man.running, draw(1, 3))
                    && s.gear_until <= now
                {
                    s.gear_until = now + length(&name);
                    cues.push(Cue { who: man.who, name, at: man.at, priority: Some(GEAR_PRIORITY) });
                    sounded = true;
                }
            }
            let Some(brush) = s.brush.filter(|_| !sounded && s.rustle_steps <= 0) else { continue };
            s.rustle_steps = draw(STEPS.0, STEPS.1);
            if rustle_total(draw(1, 100), man, way) < 0 {
                continue;
            }
            let name = rustle_name(brush, draw(1, 3));
            if s.rustle_until <= now {
                s.rustle_until = now + length(&name);
                cues.push(Cue { who: man.who, name, at: man.at, priority: None });
            }
        }
        cues
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn man() -> Man {
        Man {
            who: Who::Player(0), at: [0.0; 3], on_ground: true, facing: 0.0, pace: Pace::Walk, moving: true, running: false,
            crouched: false, ladder: false, operative: true, kit: Kit { stealth: 0, ..Kit::default() }, material: Some(1),
        }
    }

    fn with(f: impl FnOnce(&mut Man)) -> Man {
        let mut m = man();
        f(&mut m);
        m
    }

    fn gun(hold: &str, reload: &str) -> Man {
        with(|m| m.kit.primary = Some((hold.into(), reload.into())))
    }

    #[test]
    fn the_gear_roll_adds_each_term_and_takes_off_the_stealth() {
        let w = Way::default();
        // Walking adds -5 to the roll
        assert_eq!(gear_total(50, &man(), w), 45);
        assert_eq!(gear_total(50, &with(|m| m.running = true), w), 60);
        assert_eq!(gear_total(50, &with(|m| m.kit.chest = Armor::Light), w), 35);
        assert_eq!(gear_total(50, &with(|m| m.kit.chest = Armor::Heavy), w), 80);
        assert_eq!(gear_total(50, &gun("subgun", "subgun"), w), 48);
        // A hold word the game does not know counts as a subgun's
        assert_eq!(gear_total(50, &gun("whatever", "subgun"), w), 48);
        assert_eq!(gear_total(50, &gun("long arm", "shotgun"), w), 51);
        assert_eq!(gear_total(50, &gun("long arm", "subgun"), w), 45);
        // The subgun's hold wins over a shotgun's reload
        assert_eq!(gear_total(50, &gun("subgun", "shotgun"), w), 48);
        assert_eq!(gear_total(50, &with(|m| m.kit.zoomed = true), w), 65);
        assert_eq!(gear_total(50, &with(|m| m.kit.wounded = true), w), 60);
        assert_eq!(gear_total(50, &with(|m| (m.kit.charges, m.kit.breaching) = (3, 1)), w), 75);
        assert_eq!(gear_total(50, &man(), Way { side: true, back: false }), 55);
        assert_eq!(gear_total(50, &man(), Way { side: false, back: true }), 65);
        assert_eq!(gear_total(50, &with(|m| m.ladder = true), w), 65);
        assert_eq!(gear_total(50, &with(|m| m.kit.stealth = 70), w), -25);
    }

    #[test]
    fn the_rustle_roll_has_its_own_terms() {
        let w = Way::default();
        assert_eq!(rustle_total(50, &man(), w), 45);
        assert_eq!(rustle_total(50, &with(|m| m.running = true), w), 60);
        assert_eq!(rustle_total(50, &with(|m| m.kit.chest = Armor::Light), w), 35);
        assert_eq!(rustle_total(50, &with(|m| m.kit.chest = Armor::Heavy), w), 60);
        assert_eq!(rustle_total(50, &gun("subgun", "subgun"), w), 48);
        assert_eq!(rustle_total(50, &gun("long arm", "shotgun"), w), 51);
        assert_eq!(rustle_total(50, &with(|m| m.kit.zoomed = true), w), 65);
        assert_eq!(rustle_total(50, &with(|m| m.kit.wounded = true), w), 60);
        // Only the breaching charges weigh in the rustle
        assert_eq!(rustle_total(50, &with(|m| (m.kit.charges, m.kit.breaching) = (3, 1)), w), 55);
        assert_eq!(rustle_total(50, &man(), Way { side: true, back: false }), 50);
        assert_eq!(rustle_total(50, &man(), Way { side: false, back: true }), 55);
        // A ladder adds nothing to it
        assert_eq!(rustle_total(50, &with(|m| m.ladder = true), w), 45);
        assert_eq!(rustle_total(50, &with(|m| m.kit.stealth = 70), w), -25);
    }

    #[test]
    fn the_total_picks_one_of_three_names_and_running_changes_the_letter() {
        assert_eq!(gear_name(-1, false, 1), None);
        assert_eq!(gear_name(0, false, 1).as_deref(), Some("F_TWINT1.WAV"));
        assert_eq!(gear_name(9, false, 2).as_deref(), Some("F_TWINT2.WAV"));
        assert_eq!(gear_name(10, false, 3).as_deref(), Some("F_TWLEQ3.WAV"));
        assert_eq!(gear_name(24, false, 1).as_deref(), Some("F_TWLEQ1.WAV"));
        assert_eq!(gear_name(25, false, 1).as_deref(), Some("F_TWHEQ1.WAV"));
        assert_eq!(gear_name(200, true, 2).as_deref(), Some("F_TRHEQ2.WAV"));
        assert_eq!(gear_name(0, true, 1).as_deref(), Some("F_TRINT1.WAV"));
    }

    /// Dice that always give the top of their range, but the count: the roll is 100 and the variant 3
    fn dice(count: i32) -> impl FnMut(i32, i32) -> i32 {
        move |lo, hi| if (lo, hi) == (5, 15) { count } else { hi }
    }

    /// `men` moved 10 units a frame along +z for `frames` frames, each frame 0.1 s; the names heard with their frame
    fn walk(g: &mut GearNoise, m: &mut Man, frames: std::ops::Range<usize>, draw: &mut dyn FnMut(i32, i32) -> i32) -> Vec<(usize, String)> {
        let mut heard = Vec::new();
        for i in frames {
            m.at = [0.0, 0.0, i as f32 * 10.0];
            for c in g.frame_with(std::slice::from_ref(m), i as f32 * 0.1, &mut |_| 0.05, draw) {
                assert_eq!(c.at, m.at, "from where he is");
                assert_eq!(c.who, m.who);
                heard.push((i, c.name));
            }
        }
        heard
    }

    #[test]
    fn an_operatives_gear_is_heard_each_five_to_fifteen_steps() {
        let (mut g, mut m, mut d) = (GearNoise::default(), man(), dice(5));
        // A walk's plant is each 125 units: 5 plants are 625 units, frame 63
        let heard = walk(&mut g, &mut m, 0..200, &mut d);
        assert_eq!(heard.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [63, 125, 188]);
        assert!(heard.iter().all(|(_, n)| n == "F_TWHEQ3.WAV"), "{heard:?}");
    }

    #[test]
    fn a_change_of_pace_or_of_crouch_is_heard_at_once() {
        let (mut g, mut m, mut d) = (GearNoise::default(), man(), dice(15));
        assert!(walk(&mut g, &mut m, 0..10, &mut d).is_empty());
        m.running = true;
        assert_eq!(walk(&mut g, &mut m, 10..12, &mut d), [(10, "F_TRHEQ3.WAV".to_string())]);
        m.crouched = true;
        assert_eq!(walk(&mut g, &mut m, 12..14, &mut d).len(), 1);
        // Standing still is a pace of its own
        m.moving = false;
        assert_eq!(g.frame_with(std::slice::from_ref(&m), 1.5, &mut |_| 0.05, &mut d).len(), 1);
        assert!(g.frame_with(std::slice::from_ref(&m), 1.6, &mut |_| 0.05, &mut d).is_empty());
    }

    #[test]
    fn a_gear_sound_still_playing_takes_no_second_one() {
        let (mut g, mut m, mut d) = (GearNoise::default(), man(), dice(15));
        walk(&mut g, &mut m, 0..2, &mut d);
        m.running = true;
        assert_eq!(g.frame_with(std::slice::from_ref(&m), 1.0, &mut |_| 2.0, &mut d).len(), 1);
        m.running = false;
        assert!(g.frame_with(std::slice::from_ref(&m), 2.9, &mut |_| 2.0, &mut d).is_empty());
        m.running = true;
        assert_eq!(g.frame_with(std::slice::from_ref(&m), 3.0, &mut |_| 2.0, &mut d).len(), 1);
    }

    #[test]
    fn a_terrorist_makes_no_gear_noise_and_a_quiet_man_none() {
        let (mut g, mut d) = (GearNoise::default(), dice(5));
        let mut m = with(|m| (m.who, m.operative) = (Who::Npc(2), false));
        assert!(walk(&mut g, &mut m, 0..200, &mut d).is_empty());
        let mut quiet = with(|m| m.kit.stealth = 101);
        assert!(walk(&mut g, &mut quiet, 0..200, &mut d).is_empty());
    }

    #[test]
    fn grass_and_brush_rustle_after_five_to_fifteen_steps_on_them() {
        // The stealth that lets the rustle through and no gear noise: a terrorist
        let mut m = with(|m| (m.who, m.operative) = (Who::Npc(0), false));
        let (mut g, mut d) = (GearNoise::default(), dice(5));
        assert!(walk(&mut g, &mut m, 0..101, &mut d).is_empty(), "no rustle on concrete");
        m.material = Some(6);
        let heard = walk(&mut g, &mut m, 101..230, &mut d);
        assert_eq!(heard, [(163, "F_LEAVE3.WAV".to_string()), (225, "F_LEAVE3.WAV".to_string())]);
        // From grass into brush the count runs on; a floor the file does not name changes nothing
        m.material = Some(7);
        let heard = walk(&mut g, &mut m, 230..290, &mut d);
        assert_eq!(heard, [(288, "F_TWIG3.WAV".to_string())]);
        m.material = None;
        assert_eq!(walk(&mut g, &mut m, 290..360, &mut d), [(350, "F_TWIG3.WAV".to_string())]);
        m.material = Some(2);
        assert!(walk(&mut g, &mut m, 360..500, &mut d).is_empty());
    }

    #[test]
    fn a_gear_noise_takes_the_rustles_turn_and_the_rustle_does_not_wait_for_it_after() {
        let m = with(|m| m.material = Some(6));
        // The gear noise over at once: the rustle comes the frame after it
        let (mut g, mut d) = (GearNoise::default(), dice(5));
        let heard = walk(&mut g, &mut m.clone(), 0..65, &mut d);
        assert_eq!(heard, [(63, "F_TWHEQ3.WAV".to_string()), (64, "F_LEAVE3.WAV".to_string())]);
    }

    #[test]
    fn a_man_walking_backward_or_sideways_is_told_from_how_he_moves() {
        // Stealth 111 and a roll of 100: walking ahead -5, backward +20 more, sideways +10 more
        for (facing, expect) in [(0.0, None), (180.0, Some("F_TWLEQ3.WAV")), (90.0, Some("F_TWINT3.WAV"))] {
            let (mut g, mut d) = (GearNoise::default(), dice(5));
            let mut m = with(|m| (m.facing, m.kit.stealth) = (facing, 105));
            let heard = walk(&mut g, &mut m, 0..70, &mut d);
            assert_eq!(heard.first().map(|(_, n)| n.as_str()), expect, "facing {facing}");
        }
    }

    #[test]
    fn every_operative_and_terrorist_is_listed_and_no_hostage() {
        let level = std::rc::Rc::new(crate::demo::map());
        let world = crate::collision::CollisionWorld::from_map(&level, crate::collision::Params::default());
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, -350.0]);
        sim.add_player([100.0, 0.0, -350.0]);
        {
            let p = &mut sim.players[1];
            (p.ai_played, p.wounds, p.running, p.moved_speed, p.walk_share, p.player.on_ground) = (true, 1, true, 470.0, 1.0, true);
            p.armor.chest = Armor::Heavy;
        }
        let mind = || Some(crate::sim::terrorist::Mind::new(crate::mission::Alertness::Alert, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3));
        sim.npcs.push(crate::sim::characters::Npc { terrorist: true, mind: mind(), stealth: 80.0, walking: true, gait: crate::sim::characters::Gait::Run, yaw: 90.0, pos: [5.0, 40.0, 0.0], floor: 1.0, ..Default::default() });
        // A hostage, and a terrorist who is out of the game
        sim.npcs.push(crate::sim::characters::Npc::default());
        sim.npcs.push(crate::sim::characters::Npc { terrorist: true, mind: mind(), removed: true, ..Default::default() });
        let men = men(&sim, &|slot| 60 + slot as i32, &|_, _| Some(6));
        assert_eq!(men.iter().map(|m| (m.who, m.operative, m.kit.stealth)).collect::<Vec<_>>(), [(Who::Player(0), true, 60), (Who::Player(1), true, 61), (Who::Npc(0), false, 80)]);
        let mate = &men[1];
        assert_eq!((mate.kit.wounded, mate.running, mate.moving, mate.kit.chest, mate.pace, mate.material), (true, true, true, Armor::Heavy, Pace::Run, Some(6)));
        let t = &men[2];
        assert_eq!((t.running, t.moving, t.facing, t.at), (true, true, 90.0, [5.0, 1.0, 0.0]));
    }
}
