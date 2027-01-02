//! Taps bloom no more than auto (`Sim::tap_growth`, ours): under modern handling the growth a round opens the spread by comes
//! back to the gun's full value only once the spread has closed, for every man alike.

use std::rc::Rc;

use super::*;
use crate::collision::{CollisionWorld, Params};

fn gun(modes: &str) -> Rc<crate::weapon::Weapon> {
    let text = format!("ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n{modes}\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n");
    Rc::new(crate::weapon::parse(&text).unwrap())
}

/// A sim with two men (the second as an operative's body, shot by the same code) carrying a gun with every mode
fn armed(modern: bool, rule: bool) -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 300, ammo: 300, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([0.0, 0.0, -350.0]);
    sim.add_player([200.0, 0.0, -350.0]);
    sim.fire_select = true;
    (sim.modern_handling, sim.tap_growth) = (modern, rule);
    for slot in 0..2 {
        sim.arm(slot, &[(gun("0\t1\t0\t0"), 300)]);
    }
    let still = [Input::default(), Input::default()];
    for _ in 0..20 {
        sim.tick(&still, TICK);
    }
    sim
}

/// Each man's spread after `n` taps, `gap` seconds apart, each a tick with the trigger down
fn after_taps(sim: &mut Sim, n: usize, gap: f32) -> [f32; 2] {
    let every = (gap / TICK).round() as usize;
    for tick in 0..n * every {
        let fire = tick % every == 0;
        let inputs = [Input { fire, ..Input::default() }; 2];
        sim.tick(&inputs, TICK);
    }
    [sim.players[0].aim.angle, sim.players[1].aim.angle]
}

#[test]
fn under_modern_handling_and_the_rule_taps_on_single_bloom_less_for_every_man() {
    let (kept, reset) = (after_taps(&mut armed(true, true), 10, 0.15), after_taps(&mut armed(true, false), 10, 0.15));
    for slot in 0..2 {
        assert!(kept[slot] < reset[slot], "slot {slot}: kept {} reset {}", kept[slot], reset[slot]);
    }
    assert_eq!(kept[0].to_bits(), kept[1].to_bits(), "the man the player plays and an operative alike");
}

#[test]
fn under_original_handling_the_rule_changes_nothing() {
    let (on, off) = (after_taps(&mut armed(false, true), 10, 0.15), after_taps(&mut armed(false, false), 10, 0.15));
    assert_eq!(on.map(f32::to_bits), off.map(f32::to_bits));
}

#[test]
fn under_modern_handling_taps_spaced_past_the_close_time_are_as_before() {
    let (on, off) = (after_taps(&mut armed(true, true), 6, 1.0), after_taps(&mut armed(true, false), 6, 1.0));
    assert_eq!(on.map(f32::to_bits), off.map(f32::to_bits));
}

#[test]
fn a_terrorists_rounds_open_its_spread_as_the_gun_has_it_under_the_rule() {
    use crate::mission::{Alertness, Stance};
    use crate::sim::aim::MP5K;
    use crate::sim::terrorist::Mind;
    let spreads = |rule: bool| -> Vec<u32> {
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let npc = crate::sim::characters::Npc { pos: [0.0, 0.0, 300.0], floor: 0.0, yaw: 180.0, stance: Some(Stance::Stand), mind: Some(Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3)), ..Default::default() };
        let mut sim = Sim::new(level, world, config, None, vec![npc]);
        sim.add_player([0.0, 0.0, -350.0]);
        sim.god = true;
        (sim.modern_handling, sim.tap_growth) = (true, rule);
        let still = Input { run: true, ..Input::default() };
        (0..(2.0 / TICK) as usize).map(|_| {
            sim.tick(&[still], TICK);
            sim.npcs[0].mind.as_ref().expect("an armed terrorist").aim.angle.to_bits()
        }).collect()
    };
    let off = spreads(false);
    assert!(off.iter().any(|&a| f32::from_bits(a) > 0.0), "the terrorist never aimed");
    assert_eq!(spreads(true), off);
}

// What the crosshair opens by (`Sim::spread_and_rest`): how much wider the spread is than the gun's of the same man standing still
#[test]
fn the_opening_is_none_at_rest_and_the_same_for_every_man_and_grows_as_he_moves_or_fires() {
    for modern in [false, true] {
        let mut sim = armed(modern, true);
        // An operative's own part of the spread, wider than the player's
        sim.players[1].spread_base = Some(3.0);
        for _ in 0..240 {
            sim.tick(&[Input::default(); 2], TICK);
        }
        for slot in 0..2 {
            assert!(sim.players[slot].aim.angle > 0.0);
            assert_eq!(sim.spread_and_rest(slot), [sim.players[slot].aim.angle; 2], "slot {slot} at rest");
        }
        let run = Input { forward: true, run: true, ..Input::default() };
        for _ in 0..30 {
            sim.tick(&[run; 2], TICK);
        }
        for slot in 0..2 {
            let [now, rest] = sim.spread_and_rest(slot);
            assert!(now == sim.players[slot].aim.angle && now > 2.0 * rest, "slot {slot}: {now} {rest}");
        }
    }
}

// The crosshair's blink goes by `Sim::spread_left` of the man the view is on, whoever moves him
#[test]
fn turning_starts_no_blink_and_a_shot_starts_one_for_the_played_man_and_a_watched_one_alike() {
    use crate::reticle::{Blink, Flicker};
    let mut sim = armed(false, false);
    let mut blinks = [Blink::default(), Blink::default()];
    let mut run = |sim: &mut Sim, ticks: usize, input: &dyn Fn(usize) -> Input| {
        let mut seen = [Vec::new(), Vec::new()];
        for tick in 0..ticks {
            sim.tick(&[input(tick); 2], TICK);
            for slot in 0..2 {
                seen[slot].push(blinks[slot].step(sim.spread_left(slot), TICK));
            }
        }
        assert_eq!(seen[0], seen[1], "the man played and another the view could be on");
        seen[0].iter().filter(|&&f| f == Flicker::Hidden).count()
    };
    assert_eq!(run(&mut sim, 240, &|_| Input::default()), 5, "the first closing");
    assert_eq!((sim.spread_left(0), sim.spread_left(1)), (0.0, 0.0));
    assert_eq!(run(&mut sim, 240, &|t| Input { yaw: (t as u16).wrapping_mul(300), ..Input::default() }), 0, "turning on the spot");
    assert_eq!(run(&mut sim, 240, &|t| Input { yaw: 239u16.wrapping_mul(300), fire: t == 0, ..Input::default() }), 5, "one shot");
}

#[test]
fn a_grenade_in_hand_closes_by_the_grenades_numbers() {
    let mut sim = armed(false, false);
    sim.blast_rules = true;
    sim.players[0].equipped_grenade = true;
    sim.players[0].aim.since = 0.25;
    sim.players[1].aim.since = 0.25;
    assert_eq!(sim.spread_left(0), sim.players[0].aim.settle(&aim::GRENADE, &aim::Handling::HAND));
    assert_eq!(sim.spread_left(1), sim.players[1].aim.settle(&sim.players[1].arms.gun(), sim.handling()));
    assert_ne!(sim.spread_left(0), sim.spread_left(1));
}
