//! Real-life frag grenades under modern handling (`Sim::real_frags`): our own table, not the original's.

use std::rc::Rc;

use super::*;
use crate::collision::Params;
use crate::equipment::GrenadeDef;
use crate::gfcm::{Armor, BodyArmor};

/// Blasts counted for one share: enough for a tolerance of 3 points
const BLASTS: usize = 4000;

/// The man at the middle of an open floor (with `walls` on it) and the chart, or none without it
fn open(walls: &[(V3, V3)], on: bool) -> Option<Sim> {
    if !std::path::Path::new("data/kit/ecm.txt").exists() {
        eprintln!("SKIPPED: no game data");
        return None;
    }
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::floor_with_boxes(0.0, 6000.0, walls);
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.ecm = crate::ecm::read(std::path::Path::new("data/kit/ecm.txt")).unwrap();
    sim.add_player([0.0, 0.0, 0.0]);
    sim.blast_rules = true;
    sim.armour_damage = true;
    sim.respawn = false;
    (sim.modern_handling, sim.real_frags) = (on, true);
    Some(sim)
}

/// Where a frag lies `meters` from the man
fn at(meters: f32) -> V3 {
    [0.0, 5.0, meters * 100.0]
}

/// Over `BLASTS` blasts `meters` from the unhurt man in `armor`: the shares, in percent, that put him down, hurt
/// him and stunned him; a hand frag's blast, or with `frag` false another of the same record
fn shares(sim: &mut Sim, armor: Armor, meters: f32, frag: bool) -> [f32; 3] {
    let mut count = [0usize; 3];
    let by = Occupant { slot: usize::MAX, joined: 0 };
    for _ in 0..BLASTS {
        let p = &mut sim.players[0];
        (p.hp, p.wounds, p.respawn_at, p.armor) = (PLAYER_HP, 0, None, BodyArmor { chest: armor, ..BodyArmor::LIGHT });
        sim.frag_blast = frag;
        let stunned = sim.explosion_damage(at(meters), None, by, None, "Grenade", None, &mut Vec::new());
        sim.frag_blast = false;
        let p = &sim.players[0];
        let down = p.respawn_at.is_some() || p.hp <= 0.0;
        count[0] += usize::from(down);
        count[1] += usize::from(down || p.hp < PLAYER_HP);
        count[2] += usize::from(!stunned.is_empty());
    }
    count.map(|n| n as f32 * 100.0 / BLASTS as f32)
}

const ARMORS: [Armor; 3] = [Armor::Light, Armor::Standard, Armor::Heavy];

/// Metres, then down and hurt in percent for no, standard and heavy armour
const WANTED: [(f32, [f32; 3], [f32; 3]); 7] = [
    (5.0, [80.0, 70.0, 55.0], [97.0, 95.0, 90.0]),
    (7.5, [47.5, 40.0, 30.0], [86.0, 82.5, 75.0]),
    (10.0, [15.0, 10.0, 5.0], [75.0, 70.0, 60.0]),
    (12.5, [9.0, 6.0, 3.0], [62.5, 57.5, 47.5]),
    (15.0, [3.0, 2.0, 1.0], [50.0, 45.0, 35.0]),
    (20.0, [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
    (25.0, [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
];

#[test]
fn a_frag_puts_down_and_hurts_the_tables_shares_of_men_in_the_open() {
    let Some(mut sim) = open(&[], true) else { return };
    for (meters, down, hurt) in WANTED {
        for (k, armor) in ARMORS.into_iter().enumerate() {
            let got = shares(&mut sim, armor, meters, true);
            println!("{meters} m {armor:?}: down {:.1} hurt {:.1} stunned {:.1}", got[0], got[1], got[2]);
            assert!((got[0] - down[k]).abs() <= 3.0 && (got[1] - hurt[k]).abs() <= 3.0, "{meters} m {armor:?}: down and hurt {got:?}, wanted {} and {}", down[k], hurt[k]);
        }
    }
}

#[test]
fn a_frag_is_nowhere_weaker_than_the_originals() {
    let (Some(mut on), Some(mut off)) = (open(&[], true), open(&[], false)) else { return };
    for meters in [0.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0] {
        for armor in ARMORS {
            let (new, old) = (shares(&mut on, armor, meters, true), shares(&mut off, armor, meters, true));
            println!("{meters} m {armor:?}: original {old:?}, new {new:?}");
            assert!(new[0] >= old[0] - 3.0 && new[1] >= old[1] - 3.0 && new[2] >= old[2] - 3.0, "{meters} m {armor:?}: {new:?} under {old:?}");
        }
    }
}

#[test]
fn a_man_hurt_within_10_m_is_stunned_and_one_hurt_past_it_is_not() {
    let Some(mut sim) = open(&[], true) else { return };
    let near = shares(&mut sim, Armor::Standard, 9.5, true);
    assert!(near[2] >= near[1] && near[1] > 50.0, "{near:?}");
    let far = shares(&mut sim, Armor::Standard, 11.0, true);
    assert!(far[2] == 0.0 && far[1] > 50.0, "{far:?}");
}

// The original's chart ends at 15 m, so anything past it is the real frag's
#[test]
fn original_handling_the_rule_off_and_other_blasts_keep_todays_reach() {
    let Some(mut sim) = open(&[], false) else { return };
    assert_eq!(shares(&mut sim, Armor::Light, 16.0, true), [0.0; 3]);
    (sim.modern_handling, sim.real_frags) = (true, false);
    assert_eq!(shares(&mut sim, Armor::Light, 16.0, true), [0.0; 3]);
    // A charge or a mine that borrows the frag's record
    sim.real_frags = true;
    assert_eq!(shares(&mut sim, Armor::Light, 16.0, false), [0.0; 3]);
    assert!(shares(&mut sim, Armor::Light, 16.0, true)[1] > 30.0);
}

#[test]
fn a_man_behind_solid_cover_on_all_three_points_takes_nothing() {
    let wall = ([-500.0, 0.0, 395.0], [500.0, 400.0, 405.0]);
    let Some(mut sim) = open(&[wall], true) else { return };
    assert_eq!(shares(&mut sim, Armor::Light, 5.0, true), [0.0; 3]);
}

/// Whether a thing of `def` going off 17 m from the man ever hurts him, over 40 throws of it
fn thrown_hurts(sim: &mut Sim, def: Option<GrenadeDef>, by: Occupant) -> bool {
    (0..40).any(|_| {
        let p = &mut sim.players[0];
        (p.hp, p.wounds, p.respawn_at) = (PLAYER_HP, 0, None);
        let grenade = Grenade { pos: at(17.0), vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true };
        sim.thrown.push(Thrown { grenade, owner: 0, by, side: None, def: def.clone().map(Rc::new), room: None, flying: Default::default() });
        sim.tick(&[Input::default()], TICK);
        sim.players[0].hp < PLAYER_HP
    })
}

#[test]
fn a_thrown_frag_reaches_17_m_whoever_throws_it_and_a_smoke_grenade_never_does() {
    let Some(mut sim) = open(&[], true) else { return };
    let own = sim.occupant(0);
    for by in [own, Occupant { slot: usize::MAX, joined: 0 }] {
        for def in [None, Some(GrenadeDef::frag())] {
            assert!(thrown_hurts(&mut sim, def, by), "slot {}", by.slot);
        }
    }
    // The smoke grenade's record is the frag's: with its cloud off and the older rules it goes off as a blast
    sim.blast_rules = false;
    sim.smoke_cloud = false;
    assert!(!thrown_hurts(&mut sim, Some(GrenadeDef::smoke()), own));
}

#[test]
fn a_terrorist_takes_a_frags_new_reach_as_a_player_does() {
    let Some(mut sim) = open(&[], true) else { return };
    sim.players[0].player.pos = [3000.0, 0.0, 0.0];
    let by = sim.occupant(0);
    let hurt = (0..200).filter(|_| {
        sim.npcs = vec![characters::Npc::default()];
        sim.frag_blast = true;
        sim.explosion_damage(at(10.0), None, by, None, "Grenade", None, &mut Vec::new());
        sim.frag_blast = false;
        !sim.npcs[0].health.is_dead() && sim.npcs[0].health.wounds > 0 || sim.npcs[0].health.is_dead()
    }).count();
    // 75 percent of 200
    assert!((120..=180).contains(&hurt), "{hurt}");
}

#[test]
fn the_men_who_judge_a_frag_know_its_reach() {
    let Some(mut sim) = open(&[], true) else { return };
    let feet = sim.players[0].player.pos;
    for (on, meters, frag, charge) in [(true, 18.0, true, false), (true, 21.0, false, false), (false, 18.0, false, false), (false, 4.0, true, true)] {
        sim.modern_handling = on;
        assert_eq!(sim.frag_endangers("Grenade", at(meters), 0, 0, feet), frag, "{on} {meters}");
        assert_eq!(sim.blast_endangers("Grenade", at(meters), None, 0, 0, feet), charge, "{on} {meters}: another blast");
    }
    let chart = sim.ecm.explosion("Grenade").unwrap().blast_radius * 100.0;
    assert_eq!(sim.frag_reach_units(), chart);
    sim.modern_handling = true;
    assert_eq!(sim.frag_reach_units(), 2000.0);
}
