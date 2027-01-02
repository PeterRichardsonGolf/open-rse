//! Reloads and changes of what is held by the motions (`Sim::reload_rules`): their lengths, the shotgun's single
//! shells, each magazine's own rounds, and the games that keep ours.

use std::rc::Rc;

use super::reload::{self, Mags};
use super::*;
use crate::collision::{CollisionWorld, Params};
use crate::weapon::Weapon;

fn demo_with(npcs: Vec<characters::Npc>) -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, npcs);
    sim.add_player([0.0, 0.0, -350.0]);
    sim
}

fn gun(class: &str, magazine: u32) -> Rc<Weapon> {
    let text = format!("ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n{magazine}\n600\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"{class}\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n");
    Rc::new(crate::weapon::parse(&text).unwrap())
}

fn holding() -> Input {
    Input { run: true, ..Input::default() }
}

fn run(sim: &mut Sim, input: &Input, seconds: f32) -> Vec<Event> {
    (0..(seconds / TICK).round() as usize).flat_map(|_| sim.tick(&[*input], TICK)).collect()
}

/// A sim under the rule whose player carries `kit`, on the floor
fn armed(kit: &[(Rc<Weapon>, u32)]) -> Sim {
    let mut sim = demo_with(Vec::new());
    (sim.reload_rules, sim.fire_select) = (true, true);
    sim.arm(0, kit);
    run(&mut sim, &holding(), 0.2);
    sim
}

/// Seconds from the tick with the reload key down until the reload is over, with `held` held all through
fn reload_of(sim: &mut Sim, held: Input) -> f32 {
    sim.tick(&[Input { reload: true, ..held }], TICK);
    assert!(sim.players[0].reload_until.is_some(), "no reload began");
    let mut ticks = 0;
    while sim.players[0].reload_until.is_some() {
        sim.tick(&[held], TICK);
        ticks += 1;
        assert!(ticks < 2000);
    }
    ticks as f32 * TICK
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.5 * TICK
}

#[test]
fn every_class_stance_and_magazine_has_its_own_motion() {
    if crate::test_data_missing() {
        return;
    }
    // (class, crouched, empty, terrorist, frames)
    let table = [
        ("pistol", false, false, false, 86), ("pistol", false, true, false, 86),
        ("subgun", false, false, false, 100), ("subgun", false, true, false, 81),
        ("shotgun", false, false, false, 28), ("shotgun", false, true, false, 28),
        ("bolt action", false, false, false, 58),
        ("pistol", true, false, false, 90),
        ("subgun", true, false, false, 86), ("subgun", true, true, false, 73),
        ("shotgun", true, false, false, 28),
        ("bolt action", true, false, false, 81),
        ("pistol", false, false, true, 50),
        ("subgun", false, false, true, 167), ("subgun", false, true, true, 167),
        ("shotgun", false, false, true, 28),
        ("bolt action", false, false, true, 58),
        ("pistol", true, false, true, 90),
        ("subgun", true, true, true, 73),
        ("shotgun", true, false, true, 28),
        ("bolt action", true, false, true, 81),
    ];
    for (class, crouched, empty, terrorist, frames) in table {
        let got = reload::seconds(class, crouched, empty, terrorist);
        assert!(got.is_some_and(|s| (s - frames as f32 * 0.03).abs() < 1e-3), "{class} crouched {crouched} empty {empty} terrorist {terrorist}: {got:?}, {}", reload::motion(class, crouched, empty, terrorist));
    }
}

#[test]
fn a_reload_lasts_as_its_motion_standing_and_crouched_full_and_empty() {
    if crate::test_data_missing() {
        return;
    }
    for (class, crouched, ammo, seconds) in [
        ("pistol", false, 5, 2.58), ("pistol", true, 5, 2.7),
        ("subgun", false, 5, 3.0), ("subgun", false, 0, 2.43), ("subgun", true, 5, 2.58), ("subgun", true, 0, 2.19),
        ("shotgun", false, 5, 0.84), ("bolt action", false, 2, 1.74), ("bolt action", true, 2, 2.43),
    ] {
        let mut sim = armed(&[(gun(class, 10), 3)]);
        let held = Input { crouch: crouched, ..holding() };
        run(&mut sim, &held, 1.0);
        sim.players[0].ammo = ammo;
        let got = reload_of(&mut sim, held);
        assert!(close(got, seconds), "{class} crouched {crouched} ammo {ammo}: {got}");
    }
}

#[test]
fn a_load_stretches_a_reload_never_past_1_4_and_moving_adds_a_twentieth() {
    if crate::test_data_missing() {
        return;
    }
    let loaded = |armor: u32| {
        let mut sim = armed(&[(gun("subgun", 30), 3)]);
        sim.load_pace = true;
        sim.carry_armor(0, armor);
        sim.players[0].ammo = 5;
        sim
    };
    let mut sim = loaded(150);
    let factor = movement::load_factor(sim.load_of(Actor::Player(0)), 0);
    assert!(factor > 1.05 && factor < 1.4, "{factor}");
    assert!(close(reload_of(&mut sim, holding()), 3.0 * factor));
    let mut sim = loaded(600);
    assert!(close(reload_of(&mut sim, holding()), 3.0 * 1.4));
    let mut sim = loaded(600);
    assert!(close(reload_of(&mut sim, Input { forward: true, ..holding() }), 3.0 * 1.4), "moving, still 1.4");
    let mut sim = loaded(0);
    let got = reload_of(&mut sim, Input { forward: true, run: false, ..Input::default() });
    assert!(close(got, 3.0 * 1.05), "{got}");
}

#[test]
fn the_pictures_and_the_action_bar_end_with_the_reload() {
    if crate::test_data_missing() {
        return;
    }
    for (class, seconds) in [("shotgun", 0.84), ("subgun", 3.0)] {
        let mut sim = armed(&[(gun(class, 10), 3)]);
        sim.players[0].ammo = 5;
        sim.tick(&[Input { reload: true, ..holding() }], TICK);
        assert!((sim.players[0].reload_for - seconds).abs() < 1e-3, "{class}: {}", sim.players[0].reload_for);
        run(&mut sim, &holding(), seconds / 2.0);
        let r = sim.players[0].reloading(sim.time).unwrap();
        assert!((r.progress - 0.5).abs() < 0.03 && r.own_pace, "{r:?}");
        let bar = sim.action_bar(0).unwrap();
        assert!((bar.fill - 0.5).abs() < 0.03, "{class}: {}", bar.fill);
        run(&mut sim, &holding(), seconds / 2.0 + 0.1);
        assert_eq!((sim.players[0].reloading(sim.time), sim.action_bar(0)), (None, None));
    }
}

#[test]
fn a_shotgun_takes_one_shell_a_press_and_can_shoot_between_two() {
    let mut sim = armed(&[(gun("shotgun", 8), 3)]);
    sim.players[0].ammo = 3;
    let all = sim.players[0].ammo + sim.players[0].reserve;
    reload_of(&mut sim, holding());
    assert_eq!((sim.players[0].ammo, sim.players[0].ammo + sim.players[0].reserve), (4, all));
    // A shot between two shells
    let events = run(&mut sim, &Input { fire: true, ..holding() }, 0.1);
    assert_eq!(events.iter().filter(|e| matches!(e, Event::Shot { .. })).count(), 1);
    assert_eq!(sim.players[0].ammo, 3);
    for _ in 0..5 {
        reload_of(&mut sim, holding());
    }
    assert_eq!((sim.players[0].ammo, sim.players[0].reserve), (8, 18));
    sim.tick(&[Input { reload: true, ..holding() }], TICK);
    assert_eq!(sim.players[0].reload_until, None, "a full gun takes no shell");
}

#[test]
fn each_magazine_keeps_its_rounds_and_the_next_is_the_first_full_one_else_the_fullest() {
    let mut sim = armed(&[(gun("subgun", 30), 3), (gun("pistol", 12), 2)]);
    (sim.players[0].ammo, sim.players[0].reserve) = (20, 72);
    sim.players[0].mags = Mags { rounds: vec![20, 30, 30, 12], at: 0 };
    reload_of(&mut sim, holding());
    let p = &sim.players[0];
    assert_eq!((p.ammo, p.reserve, &p.mags.rounds[..], p.mags.at), (30, 62, &[20, 30, 30, 12][..], 1));
    assert_eq!(p.spare_mags, Some(3));
    // The other gun has its own magazines, and this one's are as they were on its return
    for _ in 0..2 {
        sim.tick(&[Input { gun: true, ..holding() }], TICK);
        run(&mut sim, &holding(), 2.5);
    }
    assert_eq!((sim.players[0].arms.current, sim.players[0].mags.at, sim.players[0].mags.rounds[1]), (0, 1, 30));
    // Going round from the one in the gun: the next full one
    sim.players[0].ammo = 1;
    reload_of(&mut sim, holding());
    let p = &sim.players[0];
    assert_eq!((p.ammo, p.mags.at, &p.mags.rounds[..]), (30, 2, &[20, 1, 30, 12][..]));
    // No full one left: the fullest, and an emptied one no longer counts
    sim.players[0].ammo = 0;
    reload_of(&mut sim, holding());
    let p = &sim.players[0];
    assert_eq!((p.ammo, p.mags.at, p.reserve, p.spare_mags), (20, 0, 13, Some(2)));
}

/// Seconds the change begun by `input` keeps his hands busy
fn change_of(sim: &mut Sim, input: Input) -> f32 {
    sim.tick(&[input], TICK);
    let held = Input { gun: false, grenade: false, ..input };
    let mut ticks = 0;
    while sim.players[0].arms.draw_until > sim.time {
        sim.tick(&[held], TICK);
        ticks += 1;
        assert!(ticks < 2000);
    }
    ticks as f32 * TICK
}

#[test]
fn a_change_of_guns_and_of_grenades_lasts_as_the_motions_five_frames_short() {
    if crate::test_data_missing() {
        return;
    }
    for (crouched, guns, out, back) in [(false, 0.9, 1.23, 1.23), (true, 2.34, 1.23, 2.55)] {
        let mut sim = armed(&[(gun("subgun", 30), 3), (gun("pistol", 12), 2)]);
        let held = Input { crouch: crouched, ..holding() };
        run(&mut sim, &held, 1.0);
        let got = change_of(&mut sim, Input { gun: true, ..held });
        assert!(close(got, guns), "guns, crouched {crouched}: {got}");
        let got = change_of(&mut sim, Input { grenade: true, ..held });
        assert!(close(got, out), "a grenade out, crouched {crouched}: {got}");
        let got = change_of(&mut sim, Input { gun: true, ..held });
        assert!(close(got, back), "back to the gun, crouched {crouched}: {got}");
    }
}

#[test]
fn nothing_is_shot_reloaded_thrown_or_set_until_the_change_is_over() {
    if crate::test_data_missing() {
        return;
    }
    let mut sim = armed(&[(gun("subgun", 30), 3), (gun("pistol", 12), 2)]);
    sim.tick(&[Input { gun: true, ..holding() }], TICK);
    sim.players[0].ammo = 5;
    let mode = sim.players[0].arms.mode();
    for i in 0..(0.8 / TICK) as usize {
        let events = sim.tick(&[Input { fire: i % 2 == 0, reload: true, firemode: i % 2 == 1, ..holding() }], TICK);
        assert!(!events.iter().any(|e| matches!(e, Event::Shot { .. })), "tick {i}");
        assert_eq!((sim.players[0].reload_until, sim.players[0].arms.mode()), (None, mode), "tick {i}");
    }
    run(&mut sim, &holding(), 0.2);
    let events = run(&mut sim, &Input { fire: true, ..holding() }, 0.1);
    assert!(events.iter().any(|e| matches!(e, Event::Shot { .. })));
    // A grenade is not wound up while it comes out
    sim.tick(&[Input { grenade: true, ..holding() }], TICK);
    run(&mut sim, &Input { fire: true, ..holding() }, 0.5);
    assert_eq!(sim.players[0].charge_from, None);
    run(&mut sim, &holding(), 1.0);
    run(&mut sim, &Input { fire: true, ..holding() }, 0.1);
    assert!(sim.players[0].charge_from.is_some());
}

/// Twenty seconds of shooting, reloading, changing guns and grenades: the fingerprint after each tick
fn scripted(rule: bool, modern: bool, elite: bool) -> Vec<u64> {
    let mut sim = armed(&[(gun("shotgun", 8), 3), (gun("subgun", 30), 2)]);
    (sim.reload_rules, sim.modern_handling) = (rule, modern);
    sim.players[0].elite_played = elite;
    (0..1200)
        .map(|i| {
            let input = Input { fire: i % 13 < 4, reload: i % 170 == 60, gun: i % 310 == 200, grenade: i % 530 == 400, firemode: i % 97 == 3, forward: i % 400 < 60, ..holding() };
            // (a man his own frag kills comes back as another: the mark goes with him each tick, as his team sets it)
            sim.players[0].elite_played = elite;
            sim.tick(&[input], TICK);
            sim.checksum()
        })
        .collect()
}

#[test]
fn modern_handling_and_an_elite_man_play_bit_for_bit_as_without_the_rule() {
    assert_eq!(scripted(true, true, false), scripted(false, true, false), "modern handling");
    let (with, without) = (scripted(true, false, true), scripted(false, false, true));
    assert_eq!(with.iter().zip(&without).position(|(a, b)| a != b), None, "an elite man");
    assert_ne!(scripted(true, false, false), scripted(false, false, false), "the original handling");
}

/// A terrorist 650 away, facing the player, with `rounds` in his gun
fn against(rounds: u32, magazines: u32) -> Sim {
    let mut mind = terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 4000.0, aim::MP5K, 30, 3);
    (mind.ammo, mind.magazines) = (rounds, magazines);
    let at = [0.0, 0.0, 300.0];
    let npc = characters::Npc { pos: at, floor: 0.0, yaw: 180.0, stance: Some(crate::mission::Stance::Stand), mind: Some(mind), ..Default::default() };
    let mut sim = demo_with(vec![npc]);
    sim.reload_rules = true;
    sim
}

/// Ticks until the terrorist has a reload or draw under way, and its length
fn until_busy(sim: &mut Sim) -> f32 {
    for _ in 0..(8.0 / TICK) as usize {
        sim.tick(&[holding()], TICK);
        let m = sim.npcs[0].mind.as_ref().unwrap();
        if m.reload_until.is_some() {
            return m.reload_for;
        }
    }
    panic!("he never reloaded");
}

#[test]
fn a_terrorist_reloads_by_his_own_motion() {
    if crate::test_data_missing() {
        return;
    }
    let mut sim = against(1, 2);
    let got = until_busy(&mut sim);
    assert!((got - 5.01).abs() < 1e-3, "{got}");
    run(&mut sim, &holding(), 4.9);
    assert_eq!(sim.npcs[0].mind.as_ref().unwrap().ammo, 0);
    run(&mut sim, &holding(), 0.2);
    assert!(sim.npcs[0].mind.as_ref().unwrap().reload_until.is_none());
}

#[test]
fn a_terrorist_draws_his_sidearm_as_a_change_of_guns() {
    if crate::test_data_missing() {
        return;
    }
    let mut sim = against(0, 0);
    let m = sim.npcs[0].mind.take().unwrap();
    sim.npcs[0].mind = Some(m.with_sidearm(0, aim::MP5K, 15, 2));
    let got = until_busy(&mut sim);
    assert!((got - 0.9).abs() < 1e-3, "{got}");
}

#[test]
fn a_terrorists_shotgun_takes_a_shell_at_a_time() {
    let path = std::path::Path::new("data/character/team_hrt/blue_M_a.CRP");
    let Some(mut chars) = characters::Characters::load(path, "up_none_cyc") else { return };
    chars.weapons.push(("tw_test.wpn".to_string(), (*gun("shotgun", 8)).clone()));
    let at = chars.weapons.len() - 1;
    let mut sim = against(0, 2);
    sim.characters = Some(chars);
    sim.npcs[0].weapon = Some(at);
    let m = sim.npcs[0].mind.as_mut().unwrap();
    (m.magazine, m.shotgun) = (8, true);
    // Nobody to shoot at: he loads until the gun is full
    sim.players[0].active = false;
    let mut seen = vec![0];
    for _ in 0..(10.0 / TICK) as usize {
        run(&mut sim, &holding(), TICK);
        let ammo = sim.npcs[0].mind.as_ref().unwrap().ammo;
        if seen.last() != Some(&ammo) {
            seen.push(ammo);
        }
    }
    assert_eq!(seen, [0, 1, 2, 3, 4, 5, 6, 7, 8]);
    let m = sim.npcs[0].mind.as_ref().unwrap();
    assert_eq!((m.magazines, m.loose), (1, 0));
}
