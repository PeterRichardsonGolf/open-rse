use std::rc::Rc;

use super::device_break::{faces_met, piece_box, DeviceModel};
use super::*;
use crate::equipment::{ChargeKind, DropKind};
use crate::gadget::{Placed, Puck};

/// A shotgun of the game's buckshot, whose pellets have damage to things by the game's chart
const SHOTGUN: &str = "ST_EQP_SHOT\n\"i.rsb\"\n\"a.rsb\"\n7\n1\n1\t1\t0\t0\n\"s.wav\"\n\"NONE\"\n\"NONE\"\n\"r.wav\"\n\"m.wav\"\n\"NONE\"\n\"long arm\"\n\"shotgun\"\n\"long arm\"\n\"rsw_shotgun.qob\"\n0.00\t-76.00\t11.00\n1.00\n1\n\"12ga. 00 Buckshot\" 4\n\"12ga. 00 Buckshot\"\n2.33\n2.96\n7.38\n10.53\n18.09\n0.80\n2.89\n1.57\n0.33\n1\n1.25\n0\n31\n\"shotgun sight\"\n";

/// A floor and one shut door across z at the origin, a man well off, and each device's model a box 10 wide and high
fn room() -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::floor_with_door(0.0, 3000.0, &[], ([-50.0, 0.0, -2.0], [50.0, 200.0, 2.0]));
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([0.0, 0.0, -2000.0]);
    sim.god = true;
    sim.objects_break = true;
    for model in ["c4.rob", "hbpuck.sob"] {
        sim.device_models.insert(model.to_string(), Some(Rc::new(DeviceModel { bounds: ([-5.0, 0.0, -5.0], [5.0, 10.0, 5.0]), faces: Vec::new(), foot: [0.0; 3] })));
    }
    sim
}

fn c4(sim: &mut Sim, x: f32, z: f32) {
    sim.gadgets.placed.push(Placed { kind: ChargeKind::C4, pos: [x, 0.0, z], facing: [0.0, 0.0, 1.0], normal: [0.0, 1.0, 0.0], door: None, by: 0, record: "C4".into(), model: Some("c4.rob".into()), leaf: None, id: 0, set_at: 0.0 });
}

fn puck(sim: &mut Sim, x: f32, z: f32) {
    let mut p = Puck::sensor([x, 0.0, z], 0);
    p.kind = DropKind::Decoy;
    p.model = Some("hbpuck.sob".into());
    sim.gadgets.pucks.push(p);
}

/// A shot along +z at the height of a device's middle, from 300 short of the door's line, at `x`
fn shot(sim: &mut Sim, x: f32) -> Vec<Event> {
    let mut ev = Vec::new();
    sim.bullet([x, 3.0, -300.0], [0.0, 0.0, 1.0], Shooter::Player(0), &mut ev);
    ev
}

fn blasts(ev: &[Event]) -> usize {
    ev.iter().filter(|e| matches!(e, Event::Blast { .. })).count()
}

#[test]
fn any_bullet_sets_off_a_charge_at_once() {
    let mut sim = room();
    c4(&mut sim, 500.0, 0.0);
    shot(&mut sim, 520.0);
    assert_eq!(sim.gadgets.placed.len(), 1, "a shot past it");
    let ev = shot(&mut sim, 500.0);
    assert!(sim.gadgets.placed.is_empty(), "{ev:?}");
    assert!(sim.ecm.explosion("C4").is_none() || blasts(&ev) == 1, "{ev:?}");
}

#[test]
fn by_an_older_recordings_rules_a_bullet_does_nothing_to_a_device() {
    let mut sim = room();
    sim.objects_break = false;
    c4(&mut sim, 500.0, 0.0);
    puck(&mut sim, 500.0, 100.0);
    shot(&mut sim, 500.0);
    assert_eq!((sim.gadgets.placed.len(), sim.gadgets.pucks.len()), (1, 1));
}

#[test]
fn a_bullet_stopped_short_of_a_charge_leaves_it() {
    let mut sim = room();
    // Behind the door, which the shot strikes
    c4(&mut sim, 0.0, 200.0);
    shot(&mut sim, 0.0);
    assert_eq!(sim.gadgets.placed.len(), 1);
}

#[test]
fn thirty_points_of_bullets_destroy_a_device_which_throws_its_pieces() {
    if crate::test_data_missing() {
        return;
    }
    let mut sim = room();
    if sim.ecm.explosion("Grenade").is_none() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    sim.arm(0, &[(Rc::new(crate::weapon::parse(SHOTGUN).unwrap()), 3)]);
    puck(&mut sim, 500.0, 0.0);
    let ev = shot(&mut sim, 500.0);
    assert!(ev.iter().any(|e| matches!(e, Event::Sound { name, .. } if name == "C_BLMTTK.WAV")), "{ev:?}");
    let left = sim.gadgets.pucks.first().map_or(0, |p| p.points);
    assert!(left < 30, "the shot took points: {left}");
    for _ in 0..40 {
        shot(&mut sim, 500.0);
    }
    assert!(sim.gadgets.pucks.is_empty());
    assert_eq!(sim.debris.len(), usize::from(sim.debris_count));
    assert!(sim.debris.iter().all(|p| p.model == "metaldarkpln1.qob" && (0.25..=0.5).contains(&p.scale)), "{:?}", sim.debris);
}

#[test]
fn a_blast_destroys_a_device_in_its_reach_and_no_farther() {
    let mut sim = room();
    if sim.ecm.explosion("Grenade").is_none() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    puck(&mut sim, 500.0, 100.0);
    puck(&mut sim, 500.0, 2500.0);
    let by = sim.occupant(0);
    sim.blast([500.0, 20.0, 0.0], by, None, "Grenade", None, None, &mut Vec::new());
    assert_eq!(sim.gadgets.pucks.iter().map(|p| p.pos[2]).collect::<Vec<_>>(), [2500.0]);
}

#[test]
fn a_charge_set_off_sets_off_those_in_reach_once_each() {
    let mut sim = room();
    if sim.ecm.explosion("C4").is_none() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    for x in [500.0, 600.0, 700.0] {
        c4(&mut sim, x, 0.0);
    }
    c4(&mut sim, 50000.0, 0.0);
    let ev = shot(&mut sim, 500.0);
    assert_eq!(sim.gadgets.placed.iter().map(|c| c.pos[0]).collect::<Vec<_>>(), [50000.0]);
    assert_eq!(blasts(&ev), 3, "{ev:?}");
}

/// A shot as `shot`, with `energy` left in the bullet
fn spent_shot(sim: &mut Sim, x: f32, energy: f32) -> Vec<Event> {
    let eye = [x, 3.0, -300.0];
    let carry = Pierced { muzzle: eye, start: eye, flown: 0.0, energy, rooms: Vec::new(), seen: Vec::new(), doors: Vec::new(), cars: Vec::new(), devices: Vec::new(), men: Vec::new(), aim: [0.0, 0.0, 1.0] };
    let mut ev = Vec::new();
    sim.bullet_on(eye, [0.0, 0.0, 1.0], Shooter::Player(0), &mut ev, Some(carry));
    sim.harm_struck_devices(&mut ev);
    ev
}

#[test]
fn a_remote_device_stops_a_bullet_that_cannot_take_its_resistance() {
    let mut sim = room();
    if sim.gunfire.is_none() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    sim.arm(0, &[(Rc::new(crate::weapon::parse(SHOTGUN).unwrap()), 3)]);
    puck(&mut sim, 500.0, -100.0);
    c4(&mut sim, 500.0, -50.0);
    let ev = spent_shot(&mut sim, 500.0, 1.0);
    assert!(ev.iter().any(|e| matches!(e, Event::Sound { name, .. } if name == "C_BLMTTK.WAV")), "the bullet struck the device: {ev:?}");
    assert_eq!(sim.gadgets.placed.len(), 1, "and stopped there");
    spent_shot(&mut sim, 500.0, 100000.0);
    assert!(sim.gadgets.placed.is_empty(), "with energy to spare it goes on to the charge");
}

#[test]
fn a_faced_shape_is_struck_on_the_side_that_faces_the_ray_only() {
    let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
    let corners = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [0.0, 1.0, 0.0]];
    let toward = [(corners, [0.0, 0.0, -1.0])];
    let away = [(corners, [0.0, 0.0, 1.0])];
    assert_eq!(faces_met(&identity, &toward, [0.0, 0.0, -10.0], [0.0, 0.0, 1.0]), Some(10.0));
    assert_eq!(faces_met(&identity, &away, [0.0, 0.0, -10.0], [0.0, 0.0, 1.0]), None);
    assert_eq!(faces_met(&identity, &toward, [5.0, 0.0, -10.0], [0.0, 0.0, 1.0]), None);
}

#[test]
fn a_breaching_charge_is_struck_on_its_faces_not_its_box() {
    let mut sim = room();
    c4(&mut sim, 500.0, 0.0);
    sim.gadgets.placed[0].kind = ChargeKind::Breaching;
    shot(&mut sim, 500.0);
    assert_eq!(sim.gadgets.placed.len(), 1, "its model here has no face to strike");
}

#[test]
fn pieces_start_in_the_box_less_three_tenths_of_each_size_on_each_side() {
    assert_eq!(piece_box(([0.0, 0.0, -10.0], [10.0, 20.0, 20.0])), ([3.0, 6.0, -1.0], [7.0, 14.0, 11.0]));
}

#[test]
fn a_tripped_mine_is_found_again_after_a_blast_has_taken_another_off_the_list() {
    let mut sim = room();
    if sim.ecm.explosion("C4").is_none() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    // By an older recording's rules for charges. The second and third are tripped; the third's blast takes the first
    let past_reach = 600.0 + crate::gadget::PROXIMITY_REACH + 10.0;
    for x in [past_reach, 10000.0, 600.0, 50000.0] {
        c4(&mut sim, x, 0.0);
        sim.gadgets.placed.last_mut().unwrap().kind = ChargeKind::Proximity;
    }
    for x in [10000.0, 600.0] {
        sim.npcs.push(crate::sim::characters::Npc { pos: [x, 100.0, 0.0], floor: 0.0, scale: [1.0; 3], ..Default::default() });
    }
    sim.gadget_tick(0, false, TICK, &mut Vec::new());
    assert_eq!(sim.gadgets.placed.iter().map(|c| c.pos[0]).collect::<Vec<_>>(), [50000.0]);
}
