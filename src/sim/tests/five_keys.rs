//! The five keys for weapons and items (`Input::select`): the place asked for is kept until his hands are free.

use std::rc::Rc;

use super::*;
use super::tests::demo;
use crate::equipment::{GrenadeDef, ItemDef};

const SENSOR: &str = "ST_EQP_C4\n\"C4\"\n\"Remote Charge\"\n10\n\"a.rsb\"\n\"b.rsb\"\n\"c.rsb\"\n\"grenade\"\n\"c4.rob\"\n\"C4\"";

fn holding() -> Input {
    Input { run: true, ..Input::default() }
}

fn press(sim: &mut Sim, select: u8) {
    sim.tick(&[Input { select, ..holding() }], TICK);
}

fn step(sim: &mut Sim, seconds: f32) {
    for _ in 0..(seconds / TICK).round() as usize {
        sim.tick(&[holding()], TICK);
    }
}

fn gun(magazine: u32, weight: u32) -> Rc<crate::weapon::Weapon> {
    let text = format!("ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n{magazine}\n800\n1 1 1 1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n{weight}\n\"original cross\"\n");
    Rc::new(crate::weapon::parse(&text).unwrap())
}

fn gadget(name: &str, text: &str) -> Rc<ItemDef> {
    let mut def = crate::equipment::parse_item(text).unwrap();
    def.name = name.into();
    Rc::new(def)
}

/// A man with two guns, and of the items a flashbang first and a sensor second
fn kitted() -> Sim {
    let mut sim = demo();
    sim.arm(0, &[(gun(30, 30), 2), (gun(30, 10), 2)]);
    sim.equip(0, &[(Rc::new(GrenadeDef::flashbang()), 1)]);
    sim.give_items(0, &[(gadget("HeartbeatSensor", SENSOR), 1)]);
    sim.set_item_order(0, vec!["flashbang".into(), "heartbeatsensor".into()]);
    step(&mut sim, 2.0);
    sim
}

/// The place in his hand, as the five keys count them
fn held(sim: &Sim) -> (usize, bool, Option<usize>) {
    let p = &sim.players[0];
    (p.arms.current, p.equipped_grenade, sim.gadgets.loadout_of(0).and_then(|l| l.selected))
}

const PRIMARY: (usize, bool, Option<usize>) = (0, false, None);
const SECONDARY: (usize, bool, Option<usize>) = (1, false, None);

#[test]
fn each_key_takes_its_own_place_in_the_plans_order() {
    let mut sim = kitted();
    assert_eq!(held(&sim), PRIMARY);
    for (key, want) in [(SELECT_SECONDARY, SECONDARY), (SELECT_ITEM_1, (1, true, None)), (SELECT_ITEM_2, (1, false, Some(0))), (SELECT_PRIMARY, PRIMARY)] {
        press(&mut sim, key);
        step(&mut sim, 2.0);
        assert_eq!(held(&sim), want, "key {key}");
    }
}

#[test]
fn a_place_asked_for_while_he_reloads_waits_and_the_last_press_wins() {
    let mut sim = kitted();
    sim.players[0].ammo = 10;
    sim.tick(&[Input { reload: true, ..holding() }], TICK);
    let until = sim.players[0].reload_until.expect("a reload");
    press(&mut sim, SELECT_ITEM_1);
    press(&mut sim, SELECT_SECONDARY);
    while sim.time < until - TICK {
        sim.tick(&[holding()], TICK);
        assert_eq!(held(&sim), PRIMARY, "the reload was broken off");
        assert!(sim.players[0].reload_until.is_some());
    }
    step(&mut sim, 2.0);
    assert_eq!(held(&sim), SECONDARY);
    // The primary's reload went through
    assert_eq!(sim.players[0].arms.held[0].ammo, 30);
}

#[test]
fn nothing_for_the_place_in_hand_or_an_empty_one_and_an_empty_one_drops_what_was_asked() {
    let mut sim = demo();
    sim.arm(0, &[(gun(30, 30), 2)]);
    step(&mut sim, 2.0);
    for key in [SELECT_PRIMARY, SELECT_SECONDARY, SELECT_ITEM_2] {
        press(&mut sim, key);
        assert_eq!(held(&sim), PRIMARY);
        assert!(sim.players[0].wanted.is_none() && sim.players[0].arms.draw_until <= sim.time, "key {key}");
    }
    // Asked while busy, then an empty place: the last press wins
    let mut sim = kitted();
    sim.give_items(0, &[]);
    sim.players[0].ammo = 10;
    sim.tick(&[Input { reload: true, ..holding() }], TICK);
    press(&mut sim, SELECT_SECONDARY);
    press(&mut sim, SELECT_ITEM_2);
    step(&mut sim, 6.0);
    assert_eq!(held(&sim), PRIMARY);
}

#[test]
fn next_goes_round_the_filled_places_used_up_ones_among_them() {
    let mut sim = kitted();
    sim.players[0].grenades_left = 0;
    let want = [SECONDARY, (1, true, None), (1, false, Some(0)), PRIMARY];
    for (n, want) in want.into_iter().enumerate() {
        press(&mut sim, SELECT_NEXT);
        step(&mut sim, 2.0);
        assert_eq!(held(&sim), want, "press {n}");
    }
}

#[test]
fn next_pressed_twice_while_busy_moves_one_place() {
    let mut sim = kitted();
    sim.players[0].ammo = 10;
    sim.tick(&[Input { reload: true, ..holding() }], TICK);
    press(&mut sim, SELECT_NEXT);
    press(&mut sim, SELECT_NEXT);
    step(&mut sim, 6.0);
    assert_eq!(held(&sim), SECONDARY);
}

#[test]
fn the_zoom_ends_as_the_change_begins() {
    let mut sim = kitted();
    sim.weapon_zooms = true;
    sim.gadgets.loadout(0).zoom = 1;
    sim.players[0].ammo = 10;
    sim.tick(&[Input { reload: true, ..holding() }], TICK);
    sim.gadgets.loadout(0).zoom = 1;
    press(&mut sim, SELECT_PRIMARY);
    press(&mut sim, SELECT_SECONDARY);
    assert_eq!(sim.gadgets.loadout(0).zoom, 1, "the zoom went before the change began");
    let until = sim.players[0].reload_until.unwrap();
    while sim.time < until + 0.2 {
        sim.tick(&[holding()], TICK);
    }
    assert_eq!((held(&sim), sim.gadgets.loadout(0).zoom), (SECONDARY, 0));
}

#[test]
fn a_game_with_seats_takes_the_items_by_the_same_keys() {
    let mut sim = kitted();
    sim.seats = vec![Default::default()];
    sim.tick_seats(&[Input { select: SELECT_ITEM_2, ..holding() }], TICK);
    assert_eq!(held(&sim), (0, false, Some(0)));
}

/// A tick with both the key `select` and the trigger down
fn press_and_fire(sim: &mut Sim, select: u8) {
    sim.tick(&[Input { select, fire: true, ..holding() }], TICK);
}

#[test]
fn the_trigger_of_the_tick_that_takes_out_another_place_belongs_to_neither() {
    for key in [SELECT_ITEM_2, SELECT_ITEM_1, SELECT_SECONDARY] {
        for rule in [false, true] {
            let mut sim = kitted();
            sim.reload_rules = rule;
            step(&mut sim, 2.0);
            let rounds = |sim: &Sim| sim.players[0].arms.held.iter().enumerate().map(|(g, h)| if g == sim.players[0].arms.current { sim.players[0].ammo } else { h.ammo }).collect::<Vec<_>>();
            let full = rounds(&sim);
            press_and_fire(&mut sim, key);
            let p = &sim.players[0];
            assert_eq!((p.gun_trigger, p.charge_from), (false, None), "key {key} rule {rule}");
            assert_eq!(rounds(&sim), full, "key {key} rule {rule}");
        }
    }
    // A key that changes nothing leaves the trigger alone
    let mut sim = kitted();
    press_and_fire(&mut sim, SELECT_PRIMARY);
    assert!(sim.players[0].gun_trigger);
    assert_eq!(sim.players[0].ammo, 29);
}

#[test]
fn a_place_asked_for_in_a_fall_or_a_landing_is_taken_once_he_is_free() {
    for fall in [false, true] {
        let mut sim = kitted();
        let at = sim.players[0].player.pos;
        if fall {
            sim.players[0].plunge.air = Some(airfall::Air { vel: [0.0; 3], since: sim.time, from: at });
        } else {
            sim.players[0].plunge.landed = Some((sim.time, sim.time + 1.0));
        }
        press(&mut sim, SELECT_SECONDARY);
        assert_eq!(held(&sim), PRIMARY, "fall {fall}: nothing at once");
        sim.players[0].plunge = Default::default();
        step(&mut sim, 2.0);
        assert_eq!(held(&sim), SECONDARY, "fall {fall}");
    }
}
