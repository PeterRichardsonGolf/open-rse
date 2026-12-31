//! What a man carries slows him (`Sim::load_pace`): the load summed from what he has, the pace it gives a player, an
//! AI man and a terrorist alike, and the lowest stun a blast leaves.

use std::rc::Rc;

use super::*;
use crate::collision::{CollisionWorld, Params};
use crate::ecm::Stun;
use crate::equipment::{GrenadeDef, ItemDef};

fn demo() -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([0.0, 0.0, -350.0]);
    sim.add_player([150.0, 0.0, -350.0]);
    sim
}

/// A gun of `magazine` rounds that weighs `weight`
fn gun(magazine: u32, weight: u32) -> Rc<crate::weapon::Weapon> {
    let text = format!("ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n{magazine}\n800\n1 1 1 1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n{weight}\n\"original cross\"\n");
    Rc::new(crate::weapon::parse(&text).unwrap())
}

fn item(type_name: &str, name: &str, weight: u32) -> Rc<ItemDef> {
    let text = match type_name {
        "Binocular" => format!("ST_B\n\"{name}\"\nBinocular\n{weight}\n\"a.rsb\"\n\"b.rsb\"\n\"binocular\"\n1\n4.0\n"),
        "Special" => format!("ST_S\n\"{name}\"\nSpecial\n{weight}\n\"a.rsb\"\n\"b.rsb\"\n\"none\"\n"),
        _ => format!("ST_C\n\"{name}\"\n\"{type_name}\"\n{weight}\n\"a.rsb\"\n\"b.rsb\"\n\"c.rsb\"\n\"none\"\n\"c.qob\"\n\"C4\"\n"),
    };
    Rc::new(crate::equipment::parse_item(&text).unwrap())
}

/// Two guns, grenades, a charge of two, a kit and armour, on slot `slot`
fn kit_out(sim: &mut Sim, slot: usize) {
    sim.arm(slot, &[(gun(30, 34), 3), (gun(15, 8), 2)]);
    sim.equip(slot, &[(Rc::new(GrenadeDef::frag()), 3), (Rc::new(GrenadeDef::flashbang()), 2)]);
    sim.give_items(slot, &[(item("Remote Charge", "C4", 10), 2), (item("Special", "Demolitions Kit", 30), 1), (item("Binocular", "Binoculars", 20), 1)]);
    sim.carry_armor(slot, 180);
}

fn walked(sim: &mut Sim, slot: usize, seconds: f32) -> f32 {
    let from = sim.players[slot].player.pos;
    let mut inputs = vec![Input::default(); sim.players.len()];
    inputs[slot] = Input { forward: true, run: true, ..Input::default() };
    for _ in 0..(seconds / TICK).round() as usize {
        sim.tick(&inputs, TICK);
    }
    let to = sim.players[slot].player.pos;
    (to[0] - from[0]).hypot(to[2] - from[2])
}

#[test]
fn a_mans_load_is_the_sum_of_what_he_has_as_he_has_it_left() {
    let mut sim = demo();
    assert_eq!(sim.load_of(Actor::Player(0)), 0, "nothing dealt");
    kit_out(&mut sim, 0);
    // Guns: 34 and 3 magazines of 3 each, 8 and 2; three frags and two flashbangs of 5; two charges of 10; the kit,
    // the binoculars and the armour once
    let all = (34 + 9) + (8 + 6) + 15 + 10 + 20 + 30 + 20 + 180;
    assert_eq!(sim.load_of(Actor::Player(0)), all);
    // A magazine spent, a grenade thrown, a charge set
    sim.players[0].reserve -= 30;
    sim.players[0].grenades_left -= 1;
    sim.gadgets.loadouts[0].items[0].left -= 1;
    assert_eq!(sim.load_of(Actor::Player(0)), all - 3 - 5 - 10);
    // A part magazine is not a full one
    sim.players[0].reserve -= 1;
    assert_eq!(sim.load_of(Actor::Player(0)), all - 6 - 5 - 10);
}

#[test]
fn an_ai_man_with_the_players_kit_walks_at_his_pace() {
    let speed = |rule: bool, slot: usize| {
        let mut sim = demo();
        sim.load_pace = rule;
        kit_out(&mut sim, 0);
        kit_out(&mut sim, 1);
        sim.players[1].ai_played = true;
        walked(&mut sim, slot, 0.5)
    };
    assert_eq!(speed(true, 0), speed(true, 1));
    assert_eq!(speed(false, 0), speed(false, 1));
    let mut sim = demo();
    kit_out(&mut sim, 0);
    let slow = movement::slowdown(Some(sim.load_of(Actor::Player(0))), 0);
    assert!(slow < 0.85, "{slow}");
    assert!((speed(true, 0) / speed(false, 0) - slow).abs() < 0.02, "{} of {}", speed(true, 0), speed(false, 0));
}

#[test]
fn the_step_heard_of_a_loaded_man_is_still_a_run() {
    let mut sim = demo();
    sim.load_pace = true;
    kit_out(&mut sim, 1);
    walked(&mut sim, 1, 0.5);
    let p = &sim.players[1];
    assert_eq!(crate::stp::Pace::of_speed(p.moved_speed / p.walk_share, false), crate::stp::Pace::Run, "moved {}", p.moved_speed);
}

#[test]
fn a_terrorist_walks_slower_for_what_he_carries() {
    let travel = |rule: bool, weight: u32| {
        let mut sim = two_rooms_fixture::sim([400.0, 0.0, -100.0, 500.0, 300.0, 150.0], 0.0);
        sim.load_pace = rule;
        let plan = crate::mission::Plan { route: vec![crate::mission::Step::Move([0.0, 0.0, 300.0])], ..Default::default() };
        let gun = crate::sim::aim::Gun { moving: [1.9, 2.41, 6.04, 8.62, 14.83], crouched: 0.75, recoil: 2.5, close: 1.37 };
        let mind = terrorist::Mind::new(crate::mission::Alertness::Alert, 0.5, 0.5, 2000.0, gun, 30, 3).with_orders(0, Rc::new(terrorist::Orders { plan, ..Default::default() }));
        sim.npcs.push(characters::Npc { pos: [0.0, 0.0, -50.0], floor: 0.0, terrorist: true, gear_load: weight, mind: Some(mind), ..Default::default() });
        sim.tick(&[Input::default()], TICK);
        let start = sim.npcs[0].pos[2];
        for _ in 0..(1.0 / TICK) as usize {
            sim.tick(&[Input::default()], TICK);
        }
        sim.npcs[0].pos[2] - start
    };
    // Two full magazines of 3 each beyond the one in the gun
    let slow = movement::slowdown(Some(230 + 6), 0);
    let (free, loaded) = (travel(false, 230), travel(true, 230));
    assert!((loaded / free - slow).abs() < 0.03, "{loaded} of {free}, {slow}");
}

#[test]
fn a_blast_leaves_a_lowest_stun_by_the_way_he_faces() {
    let zone = crate::ecm::Zone { blast_kill: 2.0, blast_wounded: 5.0, ..Default::default() };
    let floor = |meters, facing| blast_stun_floor(&zone, meters, facing);
    assert_eq!((floor(1.0, true), floor(1.0, false)), (Stun::Dazed, Stun::Stunned));
    assert_eq!((floor(3.0, true), floor(3.0, false)), (Stun::Stunned, Stun::Nothing));
    assert_eq!((floor(6.0, true), floor(6.0, false)), (Stun::Nothing, Stun::Nothing));
}
