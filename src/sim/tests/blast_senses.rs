//! What a blast does to a man's senses (`Sim::blast_senses`): the player's man, a teammate the AI plays, a terrorist
//! and a hostage.

use std::rc::Rc;

use super::*;
use crate::collision::Params;
use crate::ecm::Stun;
use crate::gfcm::Effect;
use crate::mission::{Alertness, Stance};
use crate::sim::blast_senses::{Reach, Senses};
use crate::sim::bullet_stun::signed_degrees;
use crate::sim::terrorist::Mind;

const PLAYER: Actor = Actor::Player(0);
const MATE: Actor = Actor::Player(1);
const TERRORIST: Actor = Actor::Npc(0);
const HOSTAGE: Actor = Actor::Npc(1);
const ALL: [Actor; 4] = [PLAYER, MATE, TERRORIST, HOSTAGE];
const THEIRS: Occupant = Occupant { slot: usize::MAX, joined: 0 };
/// Where each of the four stands, far enough apart that a blast of 2 m reach at one touches no other
const AT: [V3; 4] = [[0.0, 0.0, -350.0], [600.0, 0.0, -350.0], [600.0, 0.0, 300.0], [-600.0, 0.0, 300.0]];

/// Every roll does the same: `health` and `stun` at any distance of the grenade's reach, which counts `full` meters as
/// its full blast and `far` as its wounded and stunned ranges
fn chart(health: &str, stun: &str, full: f32, far: f32) -> crate::ecm::Ecm {
    let chart = |of: &str, what: &str, damage: &str| format!("BeginChart\n0.0 100000.0 {damage}\nBeginList\n\"{what}\" 1 100\nEndList\nEndChart\n//{of}\n");
    let device = |name: &str, blast: &str| format!("\"{name}\" 0 \"grenade\"\n{blast}\n15.0 15.0\n900.0 900.0\n0.0 0.0\n1.0\n0.0 0.0\nBeginList\nEndList\n5.0 13.0\n{full} 0.0 {far} {far}\n");
    let text = format!("BeginList\n{}{}EndList\n{}{}", device("Grenade", "15.0 0.0"), device("Flashbang", "1.0 13.0"), chart("stun", stun, ""), chart("kill", health, "10"));
    crate::ecm::parse(&text).unwrap_or_else(|e| panic!("{e:?} in {text}"))
}

/// The demo room with the four under the rule, each far from the others
fn four(health: &str, stun: &str) -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mind = Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3);
    let terrorist = characters::Npc { pos: AT[2], mind: Some(mind), class: crate::equipment::MotionClass::Terrorist, ..Default::default() };
    let hostage = characters::Npc { pos: AT[3], class: crate::equipment::MotionClass::Hostage, ..Default::default() };
    let mut sim = Sim::new(level, world, config, None, vec![terrorist, hostage]);
    sim.add_player(AT[0]);
    sim.add_player(AT[1]);
    sim.players[0].own = true;
    sim.players[1].ai_played = true;
    (sim.blast_rules, sim.bullet_stun, sim.stun_reaction, sim.blast_senses) = (true, true, true, true);
    sim.ecm = chart(health, stun, 0.0, 100.0);
    sim
}

fn feet(who: Actor) -> V3 {
    AT[match who { Actor::Player(i) => i, Actor::Npc(i) => 2 + i }]
}

/// A frag `meters` from `who`, to the side of -z or with `meters` less than nothing of +z
fn frag(sim: &mut Sim, who: Actor, meters: f32) -> Vec<Event> {
    let f = feet(who);
    let mut ev = Vec::new();
    sim.blast([f[0], f[1] + 100.0, f[2] - meters * 100.0], THEIRS, None, "Grenade", None, None, &mut ev);
    ev
}

fn timer(sim: &Sim, who: Actor) -> u8 {
    sim.stun_level(who)
}

/// Ticks the stun alone, as the clock and the terrorists' minds do
fn wait(sim: &mut Sim, seconds: f32) {
    for _ in 0..(seconds / TICK).round() as usize {
        sim.time += TICK;
        let now = sim.time;
        for n in &mut sim.npcs {
            if let Some(m) = n.mind.as_mut() {
                m.stun_tick(now);
            }
        }
    }
}

/// (seconds dazed, seconds stunned at all)
fn lasts(sim: &mut Sim, who: Actor) -> (f32, f32) {
    let (mut dazed, mut any) = (0, 0);
    while timer(sim, who) > 0 && any < 1000 {
        dazed += u32::from(timer(sim, who) == 2);
        any += 1;
        wait(sim, TICK);
    }
    (dazed as f32 * TICK, any as f32 * TICK)
}

#[test]
fn a_blast_stuns_by_the_times_of_a_flash_and_an_operative_one_level_less() {
    for who in ALL {
        let operative = matches!(who, Actor::Player(_));
        for (stun, dazed, any) in [("stunned", 0.0, if operative { 0.0 } else { 3.0 }), ("dazed", if operative { 0.0 } else { 2.0 }, if operative { 1.0 } else { 5.0 }), ("wounded", if operative { 0.0 } else { 2.0 }, if operative { 1.0 } else { 5.0 })] {
            let mut sim = four("no effect", stun);
            frag(&mut sim, who, 2.0);
            let got = lasts(&mut sim, who);
            assert!((got.0 - dazed).abs() < 2.5 * TICK && (got.1 - any).abs() < 3.5 * TICK, "{who:?} {stun}: {got:?}");
        }
    }
}

#[test]
fn without_the_rule_a_blast_stuns_for_the_bullets_times() {
    for who in [PLAYER, MATE, TERRORIST] {
        let mut sim = four("no effect", "dazed");
        sim.blast_senses = false;
        let ev = frag(&mut sim, who, 2.0);
        let got = lasts(&mut sim, who);
        assert!((got.1 - 0.6).abs() < 3.5 * TICK, "{who:?}: {got:?}");
        assert!(!ev.iter().any(|e| matches!(e, Event::PlayerFlash { .. } | Event::Stunned { .. })), "{ev:?}");
    }
}

/// One passing sample on `who`
fn sample(sim: &mut Sim, who: Actor, senses: &mut Senses, carried: u8, health: Effect, reach: Reach, from: combat::Facing) -> Vec<Event> {
    let mut ev = Vec::new();
    sim.blast_sense(who, senses, carried, health, reach, from, &mut ev);
    ev
}

#[test]
fn a_wounding_sample_that_leaves_no_level_ends_the_stun() {
    for who in ALL {
        let mut sim = four("no effect", "stunned");
        let mut senses = Senses::default();
        let first = if matches!(who, Actor::Player(_)) { 2 } else { 1 };
        sample(&mut sim, who, &mut senses, first, Effect::Nothing, Reach::Within, combat::Facing::Front);
        assert_eq!(sim.stun_level(who), 1, "{who:?}");
        // One with neither does nothing
        sample(&mut sim, who, &mut senses, 0, Effect::Nothing, Reach::Within, combat::Facing::Front);
        wait(&mut sim, TICK);
        assert_eq!(sim.stun_level(who), 1, "{who:?}");
        sample(&mut sim, who, &mut senses, 0, Effect::Wounded, Reach::Within, combat::Facing::Front);
        wait(&mut sim, TICK);
        assert_eq!(sim.stun_level(who), 0, "{who:?}");
    }
}

/// The chart's `stunned` leaves an operative no level, and still writes the timer
#[test]
fn a_level_taken_off_an_operative_ends_the_stun_he_has() {
    for who in [PLAYER, MATE] {
        let mut sim = four("no effect", "stunned");
        sample(&mut sim, who, &mut Senses::default(), 2, Effect::Nothing, Reach::Within, combat::Facing::Front);
        assert_eq!(sim.stun_level(who), 1, "{who:?}");
        sample(&mut sim, who, &mut Senses::default(), 1, Effect::Nothing, Reach::Within, combat::Facing::Front);
        assert_eq!(sim.stun_level(who), 0, "{who:?}");
    }
}

#[test]
fn beyond_the_stunned_range_a_level_has_no_time_and_an_operative_loses_none() {
    for who in ALL {
        let mut sim = four("no effect", "dazed");
        let mut senses = Senses::default();
        sample(&mut sim, who, &mut senses, 2, Effect::Nothing, Reach::Beyond, combat::Facing::Front);
        wait(&mut sim, TICK);
        assert_eq!(sim.stun_level(who), 0, "{who:?}");
        // Over a stun he has, the level is written and its time runs on
        sample(&mut sim, who, &mut senses, if matches!(who, Actor::Player(_)) { 2 } else { 1 }, Effect::Nothing, Reach::Within, combat::Facing::Front);
        let ev = sample(&mut sim, who, &mut senses, 2, Effect::Nothing, Reach::Beyond, combat::Facing::Front);
        assert_eq!(sim.stun_level(who), 2, "{who:?}");
        assert!(ev.is_empty(), "{ev:?}");
    }
}

#[test]
fn a_man_the_blast_dazes_sees_white_and_dark_and_rings_and_a_stunned_one_nothing() {
    for who in [PLAYER, MATE] {
        let Actor::Player(i) = who else { unreachable!() };
        let mut sim = four("no effect", "dazed");
        let ev = frag(&mut sim, who, 4.0);
        let felt: Vec<(usize, f32, f32)> = ev.iter().filter_map(|e| match e { Event::PlayerFlash { player, seconds, whiteout, .. } if *player == i => Some((*player, *seconds, *whiteout)), _ => None }).collect();
        assert_eq!(felt, vec![(i, grenade::blind_seconds(crate::ecm::Flash::Weak), 0.0)], "{who:?}");
        for stun in ["stunned", "no effect"] {
            let mut sim = four("no effect", stun);
            let ev = frag(&mut sim, who, 8.0);
            assert!(!ev.iter().any(|e| matches!(e, Event::PlayerFlash { .. })), "{who:?} {stun}");
        }
    }
}

#[test]
fn a_dazed_man_and_one_wounded_with_no_level_are_kicked_and_no_other() {
    for who in ALL {
        let operative = matches!(who, Actor::Player(_));
        let look = |sim: &Sim| match who {
            Actor::Player(i) => [dequantize(sim.players[i].look.0), signed_degrees(sim.players[i].look.1)],
            Actor::Npc(i) => [sim.npcs[i].yaw, 0.0],
        };
        let turned = |a: f32, b: f32| (b - a + 540.0).rem_euclid(360.0) - 180.0;
        // Stunned: none
        let mut sim = four("no effect", "stunned");
        let before = look(&sim);
        sample(&mut sim, who, &mut Senses::default(), if operative { 2 } else { 1 }, Effect::Nothing, Reach::Within, combat::Facing::Front);
        assert_eq!(look(&sim), before, "{who:?}");
        // Wounded and no level: 20 to 30 each way, the other way round from behind
        let mut ways = Vec::new();
        for from in [combat::Facing::Front, combat::Facing::Back] {
            let mut sim = four("no effect", "no effect");
            let before = look(&sim);
            let ev = sample(&mut sim, who, &mut Senses::default(), 0, Effect::Wounded, Reach::Within, from);
            let after = look(&sim);
            let turn = turned(before[0], after[0]);
            assert!((19.9..=30.1).contains(&turn.abs()), "{who:?} {from:?}: {turn}");
            if operative {
                assert!((19.9..=30.1).contains(&(after[1] - before[1])), "{who:?} {from:?}: {after:?}");
                assert!(ev.iter().any(|e| matches!(e, Event::Stunned { level: 0, .. })), "{ev:?}");
            }
            ways.push(turn.signum());
        }
        assert_ne!(ways[0], ways[1], "{who:?}");
        // Dazed: 15 to 20, which an operative never is by a blast
        let mut sim = four("no effect", "dazed");
        let before = look(&sim);
        sample(&mut sim, who, &mut Senses::default(), 2, Effect::Nothing, Reach::Within, combat::Facing::Front);
        let turn = turned(before[0], look(&sim)[0]).abs();
        match operative {
            true => assert_eq!(turn, 0.0, "{who:?}"),
            false => assert!((14.9..=20.1).contains(&turn), "{who:?}: {turn}"),
        }
    }
}

/// The motion `who` plays now, if any
fn playing(sim: &Sim, who: Actor) -> Option<&'static str> {
    match who {
        Actor::Player(i) => sim.players[i].hit.map(|h| h.motion),
        Actor::Npc(i) => sim.npcs[i].gesture.map(|g| g.0).or(match sim.npcs[i].health.state {
            combat::NpcState::Reacting { motion, .. } => Some(motion),
            _ => None,
        }),
    }
}

fn kneel(sim: &mut Sim, who: Actor) {
    match who {
        Actor::Player(i) => sim.players[i].player.crouched = true,
        Actor::Npc(i) => sim.npcs[i].stance = Some(Stance::Kneel),
    }
}

#[test]
fn a_blast_that_leaves_a_level_and_no_wound_plays_the_stun_motion_standing_or_low() {
    for who in ALL {
        let operative = matches!(who, Actor::Player(_));
        for low in [false, true] {
            let cases: &[(&str, &str, &str)] = &[("stunned", "tar_u1", "tar_c1"), ("dazed", "tar_u2", "tar_c2")];
            for &(stun, up, down) in cases {
                let mut sim = four("no effect", stun);
                if low {
                    kneel(&mut sim, who);
                }
                frag(&mut sim, who, 2.0);
                let want = match (operative, low) {
                    (true, _) if stun == "stunned" => None,
                    (true, false) => Some("tmar_u"),
                    (true, true) => Some("tmar_c"),
                    (false, false) => Some(up),
                    (false, true) => Some(down),
                };
                assert_eq!(playing(&sim, who), want, "{who:?} {stun} low {low}");
            }
        }
    }
}

/// One point of `who` passes, then the blast ends: a wound from a real blast would put a terrorist down, for
/// each of his points that passes wounds him anew
fn one_point(sim: &mut Sim, who: Actor, carried: u8, health: Effect, reach: Reach) {
    let mut senses = Senses::default();
    let mut ev = sample(sim, who, &mut senses, carried, health, reach, combat::Facing::Front);
    if let Some(motion) = sim.blast_sense_end(who, &senses, combat::Facing::Front, feet(who), &mut ev) {
        sim.play_blast_motion(who, motion, None);
    }
}

#[test]
fn within_the_full_blast_or_with_a_wound_the_motion_is_the_flinch_of_a_bullet() {
    for who in ALL {
        let operative = matches!(who, Actor::Player(_));
        for (health, carried) in [(Effect::Nothing, 2), (Effect::Wounded, 2), (Effect::Wounded, 1)] {
            let mut sim = four("no effect", "no effect");
            one_point(&mut sim, who, carried, health, Reach::Full);
            let got = playing(&sim, who);
            match (operative, health, carried) {
                // His stunned level is taken off him: a wound and no level flinches
                (true, Effect::Wounded, 1) => assert!(got.is_some_and(|m| m.starts_with("th")), "{who:?}: {got:?}"),
                // An operative's daze is stunned: the rest pose
                (true, ..) => assert_eq!(got, None, "{who:?} {health:?} {carried}"),
                (false, _, 2) => assert!(got.is_some_and(|m| m.starts_with("th")), "{who:?} {health:?}: {got:?}"),
                _ => assert_eq!(got, None, "{who:?} {health:?} {carried}"),
            }
        }
        // A wound and no level: the flinch
        let mut sim = four("no effect", "no effect");
        one_point(&mut sim, who, 0, Effect::Wounded, Reach::Within);
        assert!(playing(&sim, who).is_some_and(|m| m.starts_with("th")), "{who:?}: {:?}", playing(&sim, who));
    }
}

#[test]
fn a_flash_plays_an_operatives_stun_motion_and_a_flash_proof_one_none() {
    for (ai, proof) in [(false, false), (true, false), (true, true)] {
        let i = usize::from(ai);
        let mut sim = four("no effect", "no effect");
        sim.original_flash = true;
        sim.players[i].flash_proof = proof;
        sim.players[i].look.0 = quantize(180.0);
        let f = AT[i];
        let mut ev = Vec::new();
        let eye = sim.eye(i);
        sim.flashbang([f[0], eye[1], f[2] - 300.0], None, THEIRS, None, "Flashbang", &mut ev);
        assert_eq!(playing(&sim, Actor::Player(i)), (!proof).then_some("tmar_u"), "ai {ai} proof {proof}: {ev:?}");
        // The blast's rules are a body's: they reach a flash proof man too
        let mut sim = four("no effect", "dazed");
        sim.players[i].flash_proof = proof;
        frag(&mut sim, Actor::Player(i), 2.0);
        assert_eq!(sim.stun_level(Actor::Player(i)), 1, "proof {proof}");
    }
}

/// The fragments' own burst hands the blast's stun on with no kick and no motion of its own
#[test]
fn a_bare_stun_kicks_nobody_and_plays_nothing() {
    for who in ALL {
        let mut sim = four("no effect", "no effect");
        let mut ev = Vec::new();
        let yaw = |sim: &Sim| match who {
            Actor::Player(i) => dequantize(sim.players[i].look.0),
            Actor::Npc(i) => sim.npcs[i].yaw,
        };
        let before = yaw(&sim);
        sim.blast_sense_bare(who, Stun::Dazed, &mut ev);
        assert!(sim.stun_level(who) > 0, "{who:?}");
        assert_eq!((yaw(&sim), playing(&sim, who)), (before, None), "{who:?}");
        assert!(!ev.iter().any(|e| matches!(e, Event::Stunned { .. })), "{ev:?}");
    }
}

/// The blast at -z of a man who faces +z is behind him, at +z before him
#[test]
fn a_blast_in_front_of_a_man_gives_the_front() {
    for who in ALL {
        let sim = four("no effect", "no effect");
        let f = feet(who);
        let place = match who {
            Actor::Player(i) => sim.placement(i),
            Actor::Npc(i) => sim.npc_placement(i),
        };
        for (z, side) in [(100.0, combat::Facing::Front), (-100.0, combat::Facing::Back)] {
            assert_eq!(Sim::blast_from(&place, [f[0], f[1], f[2] + z]), side, "{who:?} {z}");
        }
    }
}

#[test]
fn a_blast_and_a_flash_before_a_man_flinch_him_as_a_shot_from_the_front() {
    let mut sim = four("no effect", "dazed");
    sim.ecm = chart("no effect", "dazed", 1.5, 100.0);
    let want = sim.flinch_of(TERRORIST, combat::BodyPart::Torso, combat::Facing::Front);
    assert_ne!(want, sim.flinch_of(TERRORIST, combat::BodyPart::Torso, combat::Facing::Back));
    frag(&mut sim, TERRORIST, -1.0);
    assert_eq!(playing(&sim, TERRORIST), want);

    let mut sim = four("no effect", "no effect");
    sim.players[0].wounds = 1;
    let want = sim.flinch_of(PLAYER, combat::BodyPart::Torso, combat::Facing::Front);
    let f = feet(PLAYER);
    sim.flash_motion(PLAYER, 2, [f[0], f[1], f[2] + 100.0]);
    // A flash leaves him no level of its own here, so nothing but his wound flinches him
    (sim.players[0].dazed_until, sim.players[0].hit) = (sim.time + 1.0, None);
    sim.flash_motion(PLAYER, 2, [f[0], f[1], f[2] + 100.0]);
    assert_eq!(playing(&sim, PLAYER), want);
}

/// A wound that leaves no level on a man dazed ends the daze's time: the daze falls to stunned at the next tick, for
/// the stunned time
#[test]
fn a_wound_with_no_level_on_a_dazed_man_leaves_him_stunned_for_the_stunned_time() {
    for who in [TERRORIST, HOSTAGE] {
        let mut sim = four("no effect", "dazed");
        let mut senses = Senses::default();
        sample(&mut sim, who, &mut senses, 2, Effect::Nothing, Reach::Within, combat::Facing::Front);
        wait(&mut sim, 1.0);
        sample(&mut sim, who, &mut senses, 0, Effect::Wounded, Reach::Within, combat::Facing::Front);
        wait(&mut sim, TICK);
        let got = lasts(&mut sim, who);
        assert!(got.0 == 0.0 && (got.1 - 3.0).abs() < 3.5 * TICK, "{who:?}: {got:?}");
    }
}
