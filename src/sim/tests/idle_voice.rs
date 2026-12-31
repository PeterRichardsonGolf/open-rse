//! The yawn and the cough of a waiting terrorist, and what he fidgets with

use super::*;
use std::rc::Rc;

use crate::collision::{CollisionWorld, Params};
use crate::sim::idle::Air;
use crate::equipment::MotionClass;
use crate::mission::{Alertness, Stance};
use crate::sim::aim::MP5K;
use crate::sim::terrorist::Mind;

const TANGO: V3 = [0.0, 0.0, -100.0];

/// A terrorist and a hostage standing in the box room, with the rule as `rule` says
fn room(rule: bool) -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let npc = |name: &str, at: V3, terrorist, class| characters::Npc { pos: at, floor: at[1], stance: Some(Stance::Stand), name: name.into(), terrorist, class, ..Default::default() };
    let mut sim = Sim::new(level, world, config, None, vec![npc("Tango", TANGO, true, MotionClass::Terrorist), npc("Hostage1", [200.0, 0.0, -100.0], false, MotionClass::Hostage)]);
    sim.hostage_fright = rule;
    sim
}

/// The room the terrorist stands in, by number
fn its_room(sim: &Sim) -> u32 {
    sim.level.rooms().locate([TANGO[0], TANGO[1] + 50.0, TANGO[2]], None).unwrap() as u32
}

/// The lines that come in `seconds`, by their file names
fn heard(sim: &mut Sim, seconds: f32) -> Vec<String> {
    let mut out = Vec::new();
    for _ in 0..(seconds / TICK) as usize {
        let mut ev = Vec::new();
        sim.time += TICK;
        sim.idle_voices(TICK, &mut ev);
        out.extend(ev.into_iter().filter_map(|e| match e {
            Event::Sound { name, .. } => Some(name),
            _ => None,
        }));
    }
    out
}

fn has_voice() -> bool {
    std::path::Path::new("data/sound/english").exists()
}

#[test]
fn a_bored_terrorist_yawns_now_and_then_and_no_one_else_does() {
    if !has_voice() {
        return;
    }
    let mut sim = room(true);
    let got = heard(&mut sim, 600.0);
    assert!(got.len() > 2, "{got:?}");
    assert!(got.iter().all(|n| n == "English/re_ywn1.wav" || n == "English/re_ywn2.wav"), "{got:?}");
    assert!(got.contains(&"English/re_ywn1.wav".into()) && got.contains(&"English/re_ywn2.wav".into()), "{got:?}");
    // The yawn is played only: it moves none of the game's draws
    let before = sim.rng;
    heard(&mut sim, 100.0);
    assert_eq!(sim.rng, before);
}

#[test]
fn in_a_cold_room_he_coughs() {
    if !has_voice() {
        return;
    }
    let mut sim = room(true);
    sim.cold_rooms = vec![its_room(&sim)];
    let got = heard(&mut sim, 600.0);
    assert_eq!(sim.npcs[0].air, Air::Cold);
    assert!(!got.is_empty() && got.iter().all(|n| n.starts_with("English/re_cgh")), "{got:?}");
    assert_eq!(sim.npcs[1].air, Air::Plain);
}

#[test]
fn a_roused_one_is_silent() {
    let mut sim = room(true);
    sim.npcs[0].mind = Some(Mind::new(Alertness::Alert, 0.4, 0.3, 4000.0, MP5K, 30, 3));
    assert_eq!(heard(&mut sim, 600.0), Vec::<String>::new());
    assert_eq!(sim.npcs[0].air, Air::Roused);
}

#[test]
fn without_the_rule_the_fidgets_are_as_before() {
    let mut sim = room(false);
    sim.cold_rooms = vec![its_room(&sim)];
    heard(&mut sim, 1.0);
    assert_eq!(sim.npcs[0].air, Air::Plain);
}
