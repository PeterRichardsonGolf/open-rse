//! The fire select rule (`Sim::fire_select`): the safety, the key's busy states, the option's start mode on
//! every gun, the AI's presses of the key and the mode a man taken over keeps.

use std::rc::Rc;

use super::arms::{StartModes, StartPref};
use super::*;
use crate::collision::{CollisionWorld, Params};
use crate::weapon::Mode;

fn demo() -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([0.0, 0.0, -350.0]);
    sim.fire_select = true;
    sim
}

fn holding() -> Input {
    Input { run: true, ..Input::default() }
}

/// A gun with the file's flags line `modes` (safety, single, burst, auto)
fn gun(modes: &str) -> Rc<crate::weapon::Weapon> {
    let text = format!("ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n{modes}\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n");
    Rc::new(crate::weapon::parse(&text).unwrap())
}

const ALL: &str = "1\t1\t1\t1";

/// A sim under the rule whose player carries `kit`, the guns starting as `starts` says
fn armed(kit: &[(Rc<crate::weapon::Weapon>, u32)], starts: StartModes) -> Sim {
    let mut sim = demo();
    sim.start_modes = starts;
    sim.arm(0, kit);
    // The body lands on the floor in the first ticks: it is not in the air then
    run(&mut sim, &holding(), 0.2);
    sim
}

fn run(sim: &mut Sim, input: &Input, seconds: f32) -> Vec<Event> {
    (0..(seconds / TICK).round() as usize).flat_map(|_| sim.tick(&[*input], TICK)).collect()
}

fn shots(events: &[Event]) -> usize {
    events.iter().filter(|e| matches!(e, Event::Shot { .. })).count()
}

/// One press of the fire mode key: a tick with it down and one with it up
fn press(sim: &mut Sim, slot: usize, extra: Input) {
    let mut down = vec![Input::default(); sim.players.len()];
    down[slot] = Input { firemode: true, ..extra };
    sim.tick(&down, TICK);
    down[slot] = Input { firemode: false, ..extra };
    sim.tick(&down, TICK);
}

fn mode(sim: &Sim, slot: usize) -> Mode {
    sim.players[slot].arms.mode().unwrap()
}

#[test]
fn the_safety_is_a_mode_the_option_can_put_every_gun_in_even_one_without_the_flag() {
    let safe = StartModes([StartPref::Safety; 4]);
    // The flags line says no safety, and the gun still starts on it
    let sim = armed(&[(gun("0\t1\t0\t1"), 2)], safe);
    assert_eq!(mode(&sim, 0), Mode::Safety);
    // A gun with none of the four flags has the safety only, whatever the option
    let sim = armed(&[(gun("0\t0\t0\t0"), 2)], StartModes([StartPref::Auto; 4]));
    assert_eq!(mode(&sim, 0), Mode::Safety);
}

#[test]
fn a_mode_the_gun_lacks_gives_the_fastest_it_has() {
    let burst = StartModes([StartPref::Burst; 4]);
    assert_eq!(mode(&armed(&[(gun("1\t1\t0\t1"), 2)], burst), 0), Mode::Auto);
    assert_eq!(mode(&armed(&[(gun("1\t1\t1\t1"), 2)], burst), 0), Mode::Burst);
    let auto = StartModes([StartPref::Auto; 4]);
    assert_eq!(mode(&armed(&[(gun("1\t1\t1\t0"), 2)], auto), 0), Mode::Burst);
    assert_eq!(mode(&armed(&[(gun("1\t1\t0\t0"), 2)], auto), 0), Mode::Single);
}

#[test]
fn the_trigger_does_nothing_on_the_safety_no_shot_no_sound_and_no_reload_of_an_empty_magazine() {
    let mut sim = armed(&[(gun(ALL), 2)], StartModes([StartPref::Safety; 4]));
    let events = run(&mut sim, &Input { fire: true, ..holding() }, 1.0);
    assert_eq!(shots(&events), 0);
    assert!(!events.iter().any(|e| matches!(e, Event::Sound { .. })), "no sound");
    assert_eq!(sim.players[0].ammo, 30);
    assert!(!sim.players[0].gun_trigger && !sim.firing(0), "the trigger is not pulled");
    // An empty magazine does not start a reload either
    sim.players[0].ammo = 0;
    run(&mut sim, &Input { fire: true, ..holding() }, 1.0);
    assert!(sim.players[0].reload_until.is_none());
    // Off the safety the same trigger fires (and reloads an empty magazine)
    sim.players[0].arms.held[0].mode = Mode::Auto;
    run(&mut sim, &Input { fire: true, ..holding() }, 0.2);
    assert!(sim.players[0].reload_until.is_some());
}

#[test]
fn before_the_rule_the_trigger_fires_whatever_the_start_mode() {
    let mut sim = demo();
    sim.fire_select = false;
    sim.start_modes = StartModes([StartPref::Safety; 4]);
    sim.arm(0, &[(gun(ALL), 2)]);
    assert_eq!(mode(&sim, 0), Mode::Auto, "no safety is built: the gun starts as with auto");
    assert!(shots(&run(&mut sim, &Input { fire: true, ..holding() }, 0.5)) > 0);
}

#[test]
fn the_key_cycles_safety_single_burst_auto_and_back_skipping_the_modes_the_gun_lacks() {
    let mut sim = armed(&[(gun(ALL), 2)], StartModes([StartPref::Safety; 4]));
    let mut seen = vec![mode(&sim, 0)];
    for _ in 0..5 {
        press(&mut sim, 0, holding());
        seen.push(mode(&sim, 0));
    }
    assert_eq!(seen, [Mode::Safety, Mode::Single, Mode::Burst, Mode::Auto, Mode::Safety, Mode::Single]);
    // No burst: skipped
    let mut sim = armed(&[(gun("1\t1\t0\t1"), 2)], StartModes([StartPref::Safety; 4]));
    let mut seen = vec![];
    for _ in 0..4 {
        press(&mut sim, 0, holding());
        seen.push(mode(&sim, 0));
    }
    assert_eq!(seen, [Mode::Single, Mode::Auto, Mode::Safety, Mode::Single]);
    // A gun with the safety only stays on it
    let mut sim = armed(&[(gun("1\t0\t0\t0"), 2)], StartModes::default());
    press(&mut sim, 0, holding());
    assert_eq!(mode(&sim, 0), Mode::Safety);
}

#[test]
fn a_gun_on_the_safety_without_the_flag_leaves_it_at_the_first_press_and_never_comes_back() {
    let mut sim = armed(&[(gun("0\t1\t0\t1"), 2)], StartModes([StartPref::Safety; 4]));
    let mut seen = vec![mode(&sim, 0)];
    for _ in 0..4 {
        press(&mut sim, 0, holding());
        seen.push(mode(&sim, 0));
    }
    assert_eq!(seen, [Mode::Safety, Mode::Single, Mode::Auto, Mode::Single, Mode::Auto]);
}

#[test]
fn the_key_held_down_steps_the_mode_once() {
    let mut sim = armed(&[(gun(ALL), 2)], StartModes([StartPref::Safety; 4]));
    run(&mut sim, &Input { firemode: true, ..holding() }, 0.5);
    assert_eq!(mode(&sim, 0), Mode::Single);
    // Let go, and it steps again
    run(&mut sim, &holding(), 0.1);
    run(&mut sim, &Input { firemode: true, ..holding() }, 0.1);
    assert_eq!(mode(&sim, 0), Mode::Burst);
}

#[test]
fn the_key_is_ignored_while_the_trigger_is_held() {
    let mut sim = armed(&[(gun(ALL), 2)], StartModes([StartPref::Single; 4]));
    sim.tick(&[Input { firemode: true, fire: true, ..holding() }], TICK);
    assert_eq!(mode(&sim, 0), Mode::Single);
    // And it is not kept for later: it steps when pressed again, free
    press(&mut sim, 0, holding());
    assert_eq!(mode(&sim, 0), Mode::Burst);
}

#[test]
fn the_key_is_ignored_while_reloading() {
    let mut sim = armed(&[(gun(ALL), 2)], StartModes([StartPref::Single; 4]));
    sim.players[0].ammo = 5;
    // The reload key itself, and then the reload under way
    sim.tick(&[Input { firemode: true, reload: true, ..holding() }], TICK);
    assert!(sim.players[0].reload_until.is_some());
    assert_eq!(mode(&sim, 0), Mode::Single);
    press(&mut sim, 0, holding());
    assert_eq!(mode(&sim, 0), Mode::Single);
    run(&mut sim, &holding(), RELOAD_SECONDS + 0.2);
    press(&mut sim, 0, holding());
    assert_eq!(mode(&sim, 0), Mode::Burst);
}

#[test]
fn the_key_is_ignored_while_the_other_gun_is_being_drawn_and_the_modes_stay_on_their_guns() {
    let mut sim = armed(&[(gun(ALL), 2), (gun(ALL), 2)], StartModes([StartPref::Single; 4]));
    press(&mut sim, 0, holding());
    assert_eq!(mode(&sim, 0), Mode::Burst);
    sim.tick(&[Input { gun: true, ..holding() }], TICK);
    assert_eq!(sim.players[0].arms.current, 1);
    // Drawn: the key waits
    press(&mut sim, 0, holding());
    assert_eq!(mode(&sim, 0), Mode::Single, "the second gun is where the option put it");
    run(&mut sim, &holding(), arms::DRAW_SECONDS + 0.1);
    press(&mut sim, 0, holding());
    assert_eq!(mode(&sim, 0), Mode::Burst);
    // Back to the first: it kept its own mode through the swap
    sim.tick(&[Input { gun: true, ..holding() }], TICK);
    assert_eq!(sim.players[0].arms.held[0].mode, Mode::Burst);
    assert_eq!(sim.players[0].arms.held[1].mode, Mode::Burst);
}

#[test]
fn the_key_is_ignored_while_a_throw_is_charged_a_door_or_object_is_used_or_the_body_is_in_the_air_or_climbing() {
    let busy: [(&str, fn(&mut Sim) -> Input); 4] = [
        ("a throw", |sim| { sim.players[0].throw = Some(Throw { start: 0.0, charge: 0.5, thrown: false, motion: 0, length: THROW_SECONDS }); holding() }),
        ("a use", |_| Input { use_key: true, ..holding() }),
        ("the air", |sim| { sim.players[0].player.on_ground = false; holding() }),
        ("a climb", |sim| { sim.players[0].climbing = Some(Climb { from: [0.0, 0.0, -350.0], to: [0.0, 50.0, -350.0], start: 0.0, ledge: None }); holding() }),
    ];
    for (what, set) in busy {
        let mut sim = armed(&[(gun(ALL), 2)], StartModes([StartPref::Single; 4]));
        let input = set(&mut sim);
        sim.tick(&[Input { firemode: true, ..input }], TICK);
        assert_eq!(mode(&sim, 0), Mode::Single, "{what}");
    }
}

#[test]
fn the_key_says_nothing_unless_the_announce_setting_is_on() {
    let mut sim = armed(&[(gun(ALL), 2)], StartModes([StartPref::Safety; 4]));
    press(&mut sim, 0, holding());
    assert_eq!(sim.players[0].message.0, "");
    sim.fire_mode_announce = true;
    press(&mut sim, 0, holding());
    assert_eq!(sim.players[0].message.0, "FIRE MODE: BURST");
}

#[test]
fn the_option_reaches_every_gun_an_operatives_too_and_a_class_row_wins() {
    let mut sim = demo();
    let second = sim.add_player([50.0, 0.0, -350.0]).unwrap();
    sim.start_modes = StartModes([StartPref::Burst; 4]);
    sim.arm(0, &[(gun(ALL), 2)]);
    sim.arm(second, &[(gun(ALL), 2)]);
    assert_eq!((mode(&sim, 0), mode(&sim, second)), (Mode::Burst, Mode::Burst));
    // Before the rule only the player's own guns took it
    let mut old = demo();
    old.fire_select = false;
    old.add_player([50.0, 0.0, -350.0]);
    old.players[0].own = true;
    old.start_modes = StartModes([StartPref::Burst; 4]);
    old.arm(0, &[(gun(ALL), 2)]);
    old.arm(1, &[(gun(ALL), 2)]);
    assert_eq!((mode(&old, 0), mode(&old, 1)), (Mode::Burst, Mode::Auto));
    // A rule applied at the start reaches the guns issued before it
    let mut sim = demo();
    let second = sim.add_player([50.0, 0.0, -350.0]).unwrap();
    sim.arm(0, &[(gun(ALL), 2)]);
    sim.arm(second, &[(gun(ALL), 2)]);
    sim.set_start_modes(StartModes([StartPref::Safety; 4]));
    assert_eq!((mode(&sim, 0), mode(&sim, second)), (Mode::Safety, Mode::Safety));
}

/// Two men with a gun of every mode, the first the player's
fn two_men(starts: StartModes, global: StartPref) -> (Sim, usize) {
    let mut sim = demo();
    let second = sim.add_player([50.0, 0.0, -350.0]).unwrap();
    (sim.start_modes, sim.start_global) = (starts, global);
    for k in [0, second] {
        sim.arm(k, &[(gun(ALL), 2)]);
    }
    sim.players[0].own = true;
    // Both land on the floor first: a man in the air does not take the key
    for _ in 0..(0.2 / TICK).round() as usize {
        sim.tick(&[holding(), holding()], TICK);
    }
    (sim, second)
}

#[test]
fn with_the_option_on_full_auto_a_man_the_player_takes_over_keeps_the_mode_his_gun_has() {
    let (mut sim, second) = two_men(StartModes::default(), StartPref::Inherit);
    sim.players[second].arms.held[0].mode = Mode::Single;
    sim.make_own(0, second);
    assert_eq!(mode(&sim, second), Mode::Single);
    assert!(sim.players[second].own && !sim.players[0].own);
}

#[test]
fn a_man_the_player_takes_over_has_his_gun_in_the_preferred_rate_of_fire() {
    let (mut sim, second) = two_men(StartModes([StartPref::Single; 4]), StartPref::Single);
    // His brain has put it in auto
    sim.players[second].arms.held[0].mode = Mode::Auto;
    sim.make_own(0, second);
    assert_eq!(mode(&sim, second), Mode::Single);
    // The gun with no weapon file goes by the option too
    let (mut sim, second) = two_men(StartModes([StartPref::Single; 4]), StartPref::Single);
    sim.players[second].arms.held.clear();
    sim.players[second].arms.bare = Mode::Auto;
    sim.make_own(0, second);
    assert_eq!(sim.players[second].arms.bare, Mode::Single);
}

#[test]
fn a_gun_the_player_set_with_the_key_is_as_he_left_it_when_he_comes_back_to_the_man() {
    let (mut sim, second) = two_men(StartModes([StartPref::Single; 4]), StartPref::Single);
    press(&mut sim, 0, holding());
    assert_eq!(mode(&sim, 0), Mode::Burst, "the player's own press");
    // He goes to the other man, and the brain of the one he left puts his gun in auto
    sim.make_own(0, second);
    sim.players[0].ai_played = true;
    for _ in 0..6 {
        let pressed = sim.fire_key_for(0, None, false);
        sim.tick(&[Input { firemode: pressed, ..holding() }, holding()], TICK);
    }
    assert_eq!(mode(&sim, 0), Mode::Auto);
    sim.players[0].ai_played = false;
    sim.make_own(second, 0);
    assert_eq!(mode(&sim, 0), Mode::Burst);
}

#[test]
fn a_brain_presses_the_key_every_second_tick_until_the_gun_is_in_auto_else_burst_else_single() {
    let walk = |flags: &str| {
        let mut sim = armed(&[(gun(flags), 2)], StartModes([StartPref::Safety; 4]));
        let mut presses = Vec::new();
        for _ in 0..12 {
            let pressed = sim.fire_key_for(0, None, false);
            presses.push(pressed);
            sim.tick(&[Input { firemode: pressed, ..holding() }], TICK);
        }
        (mode(&sim, 0), presses)
    };
    // Three presses from the safety to auto, one every second tick, and then none
    let (mode, presses) = walk(ALL);
    assert_eq!(mode, Mode::Auto);
    assert_eq!(presses[..6], [true, false, true, false, true, false]);
    assert!(presses[6..].iter().all(|p| !p));
    assert_eq!(walk("1\t1\t1\t0").0, Mode::Burst);
    assert_eq!(walk("1\t1\t0\t0").0, Mode::Single);
    // A gun that has only the safety is let be (the brain never asks for it)
    assert_eq!(walk("1\t0\t0\t0").0, Mode::Safety);
}

#[test]
fn a_snipe_shooter_wants_single_and_a_brain_with_a_wish_goes_by_it() {
    let mut sim = armed(&[(gun(ALL), 2)], StartModes([StartPref::Auto; 4]));
    assert!(!sim.fire_key_for(0, None, false), "already in auto");
    assert!(sim.fire_key_for(0, None, true), "a Snipe shooter wants single");
    assert!(sim.fire_key_for(0, Some(Mode::Burst), false));
    assert!(!sim.fire_key_for(0, Some(Mode::Auto), false));
    // A gun with no single keeps what it wants otherwise
    sim = armed(&[(gun("1\t0\t1\t1"), 2)], StartModes([StartPref::Auto; 4]));
    assert!(!sim.fire_key_for(0, None, true));
}

#[test]
fn a_brain_leaves_a_gun_with_no_rounds_alone() {
    let mut sim = armed(&[(gun(ALL), 2)], StartModes([StartPref::Safety; 4]));
    assert!(sim.fire_key_for(0, None, false));
    sim.players[0].ammo = 0;
    sim.players[0].reserve = 0;
    assert!(!sim.fire_key_for(0, None, false));
}

#[test]
fn the_safety_is_in_the_checksum_through_the_mode() {
    let mut a = armed(&[(gun(ALL), 2)], StartModes([StartPref::Safety; 4]));
    let mut b = armed(&[(gun(ALL), 2)], StartModes([StartPref::Auto; 4]));
    assert_ne!(a.checksum(), b.checksum());
    a.players[0].arms.held[0].mode = Mode::Auto;
    b.players[0].arms.held[0].mode = Mode::Auto;
    assert_eq!(a.checksum(), b.checksum());
}

#[test]
fn turning_the_rule_on_at_the_first_frame_resets_the_guns_issued_before_it() {
    let mut sim = demo();
    sim.fire_select = false;
    sim.arm(0, &[(gun("0\t0\t0\t0"), 2)]);
    assert_eq!(mode(&sim, 0), Mode::Single, "the rule before: a gun with no flag fires singly");
    crate::recording::Rules { fire_select: true, ..crate::recording::Rules::default() }.apply(&mut sim);
    assert_eq!(mode(&sim, 0), Mode::Safety, "a gun with the safety only is not live");
    // Once the game has run, it is let be
    run(&mut sim, &holding(), 0.1);
    sim.players[0].arms.held[0].mode = Mode::Single;
    crate::recording::Rules { fire_select: true, ..crate::recording::Rules::default() }.apply(&mut sim);
    assert_eq!(mode(&sim, 0), Mode::Single);
}

#[test]
fn a_release_during_a_busy_tick_lets_the_next_press_through() {
    let mut sim = armed(&[(gun(ALL), 2)], StartModes([StartPref::Single; 4]));
    press(&mut sim, 0, holding());
    assert_eq!(mode(&sim, 0), Mode::Burst);
    // The key is down on a tick, then a reload begins and runs with the key up
    sim.tick(&[Input { firemode: true, ..holding() }], TICK);
    assert_eq!(mode(&sim, 0), Mode::Auto);
    sim.players[0].ammo = 5;
    sim.tick(&[Input { reload: true, ..holding() }], TICK);
    run(&mut sim, &holding(), 0.2);
    sim.players[0].reload_until = None;
    // The first free tick with the key down steps it
    sim.tick(&[Input { firemode: true, ..holding() }], TICK);
    assert_eq!(mode(&sim, 0), Mode::Safety);
}

#[test]
fn a_brain_presses_every_second_tick_even_while_the_body_is_busy() {
    let mut sim = armed(&[(gun(ALL), 2)], StartModes([StartPref::Safety; 4]));
    sim.players[0].ai_played = true;
    sim.players[0].ammo = 5;
    sim.tick(&[Input { reload: true, ..holding() }], TICK);
    assert!(sim.players[0].reload_until.is_some());
    let mut asked = Vec::new();
    for _ in 0..6 {
        let want = sim.fire_key_for(0, None, false);
        asked.push(want);
        sim.tick(&[Input { firemode: want, ..holding() }], TICK);
    }
    assert!(!asked.windows(2).any(|w| w[0] && w[1]), "{asked:?}");
    assert!(asked.iter().any(|a| *a));
}

#[test]
fn a_brain_burst_cancel_goes_through_whatever_the_key_does() {
    let mut sim = armed(&[(gun(ALL), 2)], StartModes([StartPref::Burst; 4]));
    sim.players[0].ai_played = true;
    sim.tick(&[Input { fire: true, ..holding() }], TICK);
    assert!(sim.players[0].arms.burst > 0, "a burst is under way");
    // The key is latched and the trigger let go: the key does nothing, the burst is cut short all the same
    sim.players[0].fire_key = true;
    let shots_before = sim.players[0].ammo;
    sim.tick(&[Input { firemode: true, ..holding() }], TICK);
    assert_eq!((sim.players[0].arms.burst, sim.players[0].ammo), (0, shots_before));
}

#[test]
fn a_snipe_shooter_wants_single_over_any_wish() {
    let sim = armed(&[(gun(ALL), 2)], StartModes([StartPref::Auto; 4]));
    assert!(sim.fire_key_for(0, Some(Mode::Auto), true), "the Snipe step's single comes before a tactical pick");
}

#[test]
fn the_latch_and_the_draw_lock_are_in_the_checksum_under_the_rule_only() {
    let make = |rule: bool| {
        let mut sim = armed(&[(gun(ALL), 2)], StartModes([StartPref::Single; 4]));
        sim.fire_select = rule;
        sim
    };
    for rule in [true, false] {
        let a = make(rule);
        let mut b = make(rule);
        b.players[0].fire_key = true;
        assert_eq!(a.checksum() != b.checksum(), rule, "latch, rule {rule}");
        let mut c = make(rule);
        c.players[0].arms.draw_until = c.time + 0.5;
        assert_eq!(a.checksum() != c.checksum(), rule, "draw lock, rule {rule}");
    }
}

#[test]
fn the_key_waits_when_a_grenade_or_the_other_gun_is_asked_for_on_the_same_tick() {
    let mut sim = armed(&[(gun(ALL), 2), (gun(ALL), 2)], StartModes([StartPref::Single; 4]));
    sim.tick(&[Input { firemode: true, grenade: true, ..holding() }], TICK);
    assert_eq!(sim.players[0].arms.held[0].mode, Mode::Single);
    let mut sim = armed(&[(gun(ALL), 2), (gun(ALL), 2)], StartModes([StartPref::Single; 4]));
    sim.tick(&[Input { firemode: true, gun: true, ..holding() }], TICK);
    assert_eq!(sim.players[0].arms.held[0].mode, Mode::Single);
}

/// A gun of the class and hold the file's lines say
fn gun_held(modes: &str, class: &str, hold: &str) -> Rc<crate::weapon::Weapon> {
    let text = format!("ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n{modes}\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"{class}\"\n\"subgun\"\n\"{hold}\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n");
    Rc::new(crate::weapon::parse(&text).unwrap())
}

#[test]
fn a_teammate_with_no_kit_leaves_the_safety_by_his_brains_presses() {
    let mut sim = demo();
    sim.set_start_global(StartPref::Safety);
    sim.set_start_modes(StartModes::default());
    sim.players[0].ai_played = true;
    run(&mut sim, &holding(), 0.2);
    assert!(sim.players[0].arms.held.is_empty() && sim.players[0].arms.bare == Mode::Safety);
    for _ in 0..12 {
        let want = sim.fire_key_for(0, None, false);
        sim.tick(&[Input { firemode: want, ..holding() }], TICK);
    }
    assert_eq!(sim.players[0].arms.bare, Mode::Auto);
}

#[test]
fn a_bare_gun_comes_back_from_a_respawn_set_as_the_option_says() {
    let mut sim = demo();
    sim.set_start_global(StartPref::Safety);
    sim.set_start_modes(StartModes::default());
    run(&mut sim, &holding(), 0.2);
    press(&mut sim, 0, holding());
    assert_eq!(sim.players[0].arms.bare, Mode::Single);
    sim.spawns = vec![[0.0, 0.0, -300.0]];
    sim.respawn(0);
    assert_eq!(sim.players[0].arms.bare, Mode::Safety);
}

#[test]
fn two_bare_guns_in_different_modes_or_with_a_burst_or_trigger_pending_sum_differently() {
    let make = || {
        let mut sim = demo();
        run(&mut sim, &holding(), 0.2);
        sim
    };
    let base = make().checksum();
    let mut seen = vec![base];
    for mode in [Mode::Single, Mode::Burst, Mode::Safety] {
        let mut sim = make();
        sim.players[0].arms.bare = mode;
        seen.push(sim.checksum());
    }
    let mut sim = make();
    sim.players[0].arms.burst = 2;
    seen.push(sim.checksum());
    let mut sim = make();
    (sim.players[0].arms.bare, sim.players[0].arms.down) = (Mode::Single, true);
    seen.push(sim.checksum());
    let mut all = seen.clone();
    all.sort();
    all.dedup();
    assert_eq!(all.len(), seen.len(), "{seen:?}");
}

#[test]
fn the_option_itself_reaches_the_classes_with_no_row_a_sniper_rifle_and_a_machine_gun() {
    let sniper = gun_held("1\t1\t0\t0", "sniper", "sniper");
    let lmg = gun_held("1\t0\t0\t1", "long arm", "sniper");
    assert_eq!((sniper.gun_class(), lmg.gun_class()), (crate::fov::GunClass::Sniper, crate::fov::GunClass::Lmg));
    let issue = |global: StartPref, select: bool| {
        let mut sim = demo();
        sim.fire_select = select;
        sim.start_global = global;
        sim.arm(0, &[(sniper.clone(), 2), (lmg.clone(), 2)]);
        (sim.players[0].arms.held[0].mode, sim.players[0].arms.held[1].mode)
    };
    assert_eq!(issue(StartPref::Safety, true), (Mode::Safety, Mode::Safety));
    assert_eq!(issue(StartPref::Single, true), (Mode::Single, Mode::Auto), "single, where it has it; the machine gun has none and goes fastest");
    assert_eq!(issue(StartPref::Burst, true), (Mode::Single, Mode::Auto), "no burst: the fastest each has");
    assert_eq!(issue(StartPref::Inherit, true), (Mode::Single, Mode::Auto));
    // Before the rule the rows were the four classes' only
    assert_eq!(issue(StartPref::Safety, false), (Mode::Single, Mode::Auto));
}

#[test]
fn the_implicit_gun_has_the_selector_and_the_option_too() {
    let mut sim = demo();
    sim.set_start_global(StartPref::Safety);
    sim.set_start_modes(StartModes::default());
    assert!(sim.players[0].arms.held.is_empty());
    assert_eq!(sim.players[0].arms.bare, Mode::Safety);
    run(&mut sim, &holding(), 0.2);
    let events = run(&mut sim, &Input { fire: true, ..holding() }, 0.5);
    assert_eq!((shots(&events), sim.players[0].ammo), (0, 30), "the trigger does nothing on the safety");
    // The key steps it as any gun's
    press(&mut sim, 0, holding());
    assert_eq!(sim.players[0].arms.bare, Mode::Single);
    assert!(shots(&run(&mut sim, &Input { fire: true, ..holding() }, 0.5)) >= 1);
    // Before the rule it is full auto and the key does nothing
    let mut old = demo();
    old.fire_select = false;
    old.set_start_global(StartPref::Safety);
    old.set_start_modes(StartModes::default());
    run(&mut old, &holding(), 0.2);
    press(&mut old, 0, holding());
    assert_eq!(old.players[0].arms.bare, Mode::Auto);
    assert!(shots(&run(&mut old, &Input { fire: true, ..holding() }, 0.5)) > 5);
}

#[test]
fn a_bare_guns_mode_and_the_brains_last_ask_do_not_sum_to_the_same_word() {
    let states: Vec<(Mode, bool, bool)> = [Mode::Safety, Mode::Single, Mode::Burst, Mode::Auto]
        .into_iter()
        .flat_map(|m| [false, true].into_iter().flat_map(move |pressed| [false, true].into_iter().map(move |key| (m, pressed, key))))
        .collect();
    let sums: Vec<u64> = states
        .iter()
        .map(|&(m, pressed, key)| {
            let mut sim = demo();
            sim.players[0].arms.bare = m;
            (sim.players[0].brain_pressed, sim.players[0].fire_key) = (pressed, key);
            sim.checksum()
        })
        .collect();
    for i in 0..states.len() {
        for j in i + 1..states.len() {
            assert_ne!(sums[i], sums[j], "{:?} and {:?} sum alike", states[i], states[j]);
        }
    }
}
