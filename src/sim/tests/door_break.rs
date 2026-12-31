use std::rc::Rc;

use super::*;
use crate::collision::Params;
use crate::door::{Breaking, Toughness};
use crate::gadget::Placed;
use crate::equipment::ChargeKind;

/// The leaf's middle: it stands across z at the origin
const MIDDLE: V3 = [0.0, 100.0, 0.0];

fn config() -> Config {
    Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }
}

/// A floor and `leaves` doors of `toughness` in one, with a man well off, or none without the
/// game's explosion chart
fn room(toughness: Toughness) -> Option<Sim> {
    if !std::path::Path::new("data/kit/ecm.txt").exists() {
        eprintln!("SKIPPED: no game data");
        return None;
    }
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::floor_with_door(0.0, 3000.0, &[], ([-50.0, 0.0, -2.0], [50.0, 200.0, 2.0]));
    let mut sim = Sim::new(level, world, config(), None, Vec::new());
    sim.add_player([0.0, 0.0, -2000.0]);
    sim.god = true;
    sim.door_destroyed = true;
    sim.door_breaking = vec![Breaking { toughness, half_thin: 2.0, scale: (1.0, 25.0), ..Breaking::default() }];
    Some(sim)
}

/// A charge of the class `record` on the leaf's -z face, set off by `by`
fn charge(sim: &mut Sim, by: usize, record: &str) -> Vec<Event> {
    let pos = [0.0, 100.0, -5.0];
    sim.gadgets.placed.push(Placed { kind: ChargeKind::Breaching, pos, facing: [0.0, 0.0, 1.0], normal: [0.0, 0.0, -1.0], door: Some(0), by, record: record.into(), model: None, leaf: None, id: 0, set_at: 0.0 });
    let mut ev = Vec::new();
    sim.detonate(by, &mut ev);
    ev
}

/// A frag `meters` in front of the leaf's middle
fn frag(sim: &mut Sim, meters: f32) -> Vec<Event> {
    let mut ev = Vec::new();
    let by = sim.occupant(0);
    sim.blast([MIDDLE[0], MIDDLE[1], MIDDLE[2] - meters * 100.0], by, None, "Grenade", None, None, &mut ev);
    ev
}

fn kicked(sim: &Sim) -> bool {
    !sim.door_gone(0) && sim.door_states[0].opening
}

#[test]
fn a_breaching_charge_destroys_a_heavy_door_and_only_kicks_an_extra_heavy_one() {
    let Some(mut sim) = room(Toughness::Heavy) else { return };
    let ev = charge(&mut sim, 0, "Breaching Charge");
    assert!(sim.door_gone(0) && sim.gadgets.blown.contains(&0));
    assert!(ev.iter().any(|e| matches!(e, Event::DoorDebris { door: 0, damage: 100, .. })), "{ev:?}");
    assert!(ev.iter().any(|e| matches!(e, Event::Sound { name, .. } if name == "C_DRCH.WAV")), "{ev:?}");
    assert!(!ev.iter().any(|e| matches!(e, Event::Sound { name, .. } if name == "C_GRFRAG.WAV")), "{ev:?}");
    for t in [Toughness::ExtraHeavy, Toughness::Indestructible] {
        let mut sim = room(t).unwrap();
        for _ in 0..2 {
            let ev = charge(&mut sim, 0, "Breaching Charge");
            assert!(kicked(&sim), "{t:?}");
            assert!(!ev.iter().any(|e| matches!(e, Event::DoorDebris { .. })), "{t:?}: {ev:?}");
        }
        assert!(sim.gadgets.blown.is_empty(), "a kicked door stays an ordinary door");
    }
}

#[test]
fn every_word_but_the_four_is_indestructible_and_no_door_is_under_heavy() {
    for word in ["light", "medium", "heavy"] {
        assert_eq!(Toughness::of(word).points(), (70, 60));
    }
    assert_eq!(Toughness::of("extraheavy").points(), (150, 100));
    assert_eq!(Toughness::of("indestructable"), Toughness::Indestructible);
    assert_eq!(Toughness::of("none"), Toughness::Indestructible);
}

#[test]
fn a_jammed_door_takes_nothing() {
    let Some(mut sim) = room(Toughness::Heavy) else { return };
    sim.locked_doors = true;
    sim.gadgets.jammed.push(0);
    charge(&mut sim, 0, "Breaching Charge");
    assert!(!sim.door_gone(0) && sim.door_states[0].open == 0.0 && !sim.door_states[0].opening);
    assert_eq!(sim.door_states[0].points, None);
}

#[test]
fn a_frag_destroys_a_door_to_2_83_meters_and_only_kicks_it_just_past() {
    let Some(mut sim) = room(Toughness::Heavy) else { return };
    frag(&mut sim, 2.83);
    assert!(sim.door_gone(0));
    let mut sim = room(Toughness::Heavy).unwrap();
    let ev = frag(&mut sim, 2.85);
    assert!(kicked(&sim), "{:?}", sim.door_states[0]);
    assert!(!ev.iter().any(|e| matches!(e, Event::DoorDebris { .. })));
    // The kick gave the lock back its points, and the door kept what it had
    assert_eq!(sim.door_states[0].points, Some((70, 60)));
}

#[test]
fn a_claymores_zones_reach_as_its_record_says() {
    let Ok(ecm) = crate::ecm::read(std::path::Path::new("data/kit/ecm.txt")) else { return };
    let ahead = Some([0.0, 0.0, 1.0]);
    let at = |x: f32, z: f32| ecm.thing_at("claymore", [0.0; 3], ahead, [x * 100.0, 0.0, z * 100.0]);
    assert!(at(0.0, 14.9) >= 70, "in the front zone to its blast radius: {}", at(0.0, 14.9));
    assert_eq!(at(0.0, 15.0), 0);
    assert!(at(4.0, 2.4) >= 70 && at(4.1, 2.4) < 70, "outside the front zone, 4.69 m: {} {}", at(4.0, 2.4), at(4.1, 2.4));
    assert!(at(0.0, -4.0) >= 70 && at(0.0, -4.05) < 70, "behind in the zone, 4.02 m: {} {}", at(0.0, -4.0), at(0.0, -4.05));
}

#[test]
fn a_bullet_takes_the_lock_only_and_a_shotgun_four_times_as_much() {
    let Some(mut sim) = room(Toughness::Heavy) else { return };
    let text = "ST_EQP_SHOT\n\"i.rsb\"\n\"a.rsb\"\n7\n1\n1\t1\t0\t0\n\"s.wav\"\n\"NONE\"\n\"NONE\"\n\"r.wav\"\n\"m.wav\"\n\"NONE\"\n\"long arm\"\n\"shotgun\"\n\"long arm\"\n\"rsw_shotgun.qob\"\n0.00\t-76.00\t11.00\n1.00\n1\n\"12ga. 00 Buckshot\" 4\n\"12ga. 00 Buckshot\"\n2.33\n2.96\n7.38\n10.53\n18.09\n0.80\n2.89\n1.57\n0.33\n1\n1.25\n0\n31\n\"shotgun sight\"\n";
    let shot = |sim: &mut Sim, ev: &mut Vec<Event>| sim.shoot_door(0, 3, Shooter::Player(0), MIDDLE, ev);
    let mut ev = Vec::new();
    shot(&mut sim, &mut ev);
    assert_eq!(sim.door_states[0].points, Some((70, 57)));
    sim.arm(0, &[(Rc::new(crate::weapon::parse(text).unwrap()), 3)]);
    shot(&mut sim, &mut ev);
    assert_eq!(sim.door_states[0].points, Some((70, 45)));
    for _ in 0..4 {
        shot(&mut sim, &mut ev);
    }
    assert!(kicked(&sim));
    assert!(sim.debris.is_empty() && !ev.iter().any(|e| matches!(e, Event::DoorDebris { .. })));
    // A real round fired at the leaf goes the same way
    if sim.gunfire.is_some() {
        let mut sim = room(Toughness::Heavy).unwrap();
        sim.arm(0, &[(Rc::new(crate::weapon::parse(text).unwrap()), 3)]);
        let mut ev = Vec::new();
        sim.bullet([0.0, 100.0, -150.0], [0.0, 0.0, 1.0], Shooter::Player(0), &mut ev);
        assert!(sim.door_states[0].points.is_some_and(|p| p.0 == 70 && p.1 < 60), "{:?}", sim.door_states[0]);
    }
}

#[test]
fn a_destroyed_leaf_stops_nothing_and_cannot_be_used_or_moved() {
    let Some(mut sim) = room(Toughness::Heavy) else { return };
    let (eye, through) = ([0.0, 100.0, -100.0], [0.0, 100.0, 100.0]);
    assert!(!grenade::clear_between(&sim.world, eye, through));
    charge(&mut sim, 0, "Breaching Charge");
    // The leaf stands at the end of its travel, where it would be were it only open
    let there = sim.doors[0].center(1.0);
    for at in [MIDDLE, there] {
        assert!(grenade::clear_between(&sim.world, [at[0], at[1], -100.0], [at[0], at[1], 100.0]), "{at:?}");
        assert!(sim.world.bullet_hit([at[0], at[1], -100.0], [0.0, 0.0, 1.0], 200.0).is_none(), "{at:?}");
        assert!(sim.world.door_path_clear([at[0], 0.0, -100.0], [at[0], 0.0, 100.0], 0), "{at:?}");
    }
    assert_eq!(door_target_within([there[0], 100.0, -60.0], [0.0, 0.0, 1.0], &sim.doors, &sim.door_states, 200.0), None);
    sim.set_doors_open(0.0);
    for _ in 0..30 {
        sim.tick(&[Input::default()], TICK);
    }
    assert!(sim.door_gone(0) && sim.door_states[0].open == 1.0 && sim.door_states[0].opening);
    // A new round has the door back
    sim.mark_start();
    sim.set_door_gone(0, false);
    assert!(!grenade::clear_between(&sim.world, [there[0], 100.0, -100.0], [there[0], 100.0, 100.0]));
}

#[test]
fn a_new_round_puts_a_destroyed_door_back() {
    let Some(mut sim) = room(Toughness::Heavy) else { return };
    sim.mark_start();
    charge(&mut sim, 0, "Breaching Charge");
    sim.new_round(3);
    assert!(!sim.door_gone(0) && sim.debris.is_empty());
    assert!(!grenade::clear_between(&sim.world, [0.0, 100.0, -100.0], [0.0, 100.0, 100.0]));
}

/// `room` with a second leaf in the same doorway
fn pair(toughness: Toughness) -> Option<Sim> {
    let mut sim = room(toughness)?;
    let mut other = sim.doors[0].clone();
    other.origin = [400.0, 0.0, 0.0];
    sim.doors.push(other);
    sim.door_states.push(DoorState::default());
    let breaking = sim.door_breaking[0].clone();
    sim.door_breaking.push(breaking);
    sim.blocked_portals = vec![true];
    for d in &mut sim.doors {
        d.portal = Some(0);
    }
    Some(sim)
}

#[test]
fn the_linked_leaf_opens_at_twice_its_speed_and_the_doorway_stays_open() {
    let Some(mut sim) = pair(Toughness::Heavy) else { return };
    sim.gadgets.locked.push(1);
    charge(&mut sim, 0, "Breaching Charge");
    assert!(sim.door_gone(0) && !sim.door_gone(1));
    assert!(sim.door_states[1].opening && sim.door_states[1].fast && sim.gadgets.locked.is_empty());
    assert!(!sim.blocked_portals[0]);
    let dt = 0.1;
    sim.door_states[1].advance(&sim.doors[1], dt);
    assert!((sim.door_states[1].open - 2.0 * dt / sim.doors[1].seconds).abs() < 1e-5, "{}", sim.door_states[1].open);
    // Shut again, the doorway stays open for the rest of the mission
    sim.door_states[1] = DoorState::default();
    sim.tick(&[Input::default()], TICK);
    assert!(!sim.blocked_portals[0]);
}

#[test]
fn a_second_charge_on_the_leaf_goes_off_with_it() {
    let Some(mut sim) = room(Toughness::Heavy) else { return };
    sim.gadgets.placed.push(Placed { kind: ChargeKind::Breaching, pos: [20.0, 100.0, -5.0], facing: [0.0, 0.0, 1.0], normal: [0.0, 0.0, -1.0], door: Some(0), by: 1, record: "Breaching Charge".into(), model: None, leaf: None, id: 0, set_at: 0.0 });
    let ev = charge(&mut sim, 0, "Breaching Charge");
    assert!(sim.gadgets.placed.is_empty());
    assert_eq!(ev.iter().filter(|e| matches!(e, Event::Blast { .. })).count(), 2, "{ev:?}");
}

#[test]
fn an_ai_mans_charge_destroys_the_door_as_the_players_does() {
    let Some(mut sim) = room(Toughness::Heavy) else { return };
    sim.add_player([300.0, 0.0, -2000.0]);
    sim.players[1].ai_played = true;
    charge(&mut sim, 1, "Breaching Charge");
    assert!(sim.door_gone(0));
}

#[test]
fn without_the_rule_a_charge_only_snaps_the_door_open() {
    let Some(mut sim) = room(Toughness::Heavy) else { return };
    sim.door_destroyed = false;
    charge(&mut sim, 0, "Breaching Charge");
    assert!(!sim.door_gone(0) && sim.door_states[0].open == 1.0 && sim.gadgets.blown.contains(&0));
}

#[test]
fn a_piece_flies_from_the_blast_and_lies_still_on_the_floor() {
    let Some(mut sim) = room(Toughness::Heavy) else { return };
    sim.door_breaking[0].debris = vec!["woodwarmdkcnr1.qob".into()];
    charge(&mut sim, 0, "Breaching Charge");
    assert_eq!(sim.debris.len(), 4);
    for p in &sim.debris {
        let speed = (p.vel.iter().map(|v| v * v).sum::<f32>()).sqrt();
        assert!((1170.0..=2270.0).contains(&speed) && p.vel[2] > 0.0, "{speed} {:?}", p.vel);
        assert!((1.0..=25.0).contains(&p.scale));
    }
    for _ in 0..(25.0 / TICK) as usize {
        sim.tick(&[Input::default()], TICK);
    }
    assert!(!sim.debris.is_empty() && sim.debris.iter().all(|p| p.rest), "{:?}", sim.debris);
    for p in &sim.debris {
        assert!(p.pos[1].abs() < 2.0 && p.turn[1][1] > 0.99, "flat on the floor: {p:?}");
    }
}

#[test]
fn a_real_record_throws_its_models_in_order_as_many_as_the_detail_level_says() {
    let path = std::path::Path::new("data/map/rm11/rm11.map");
    if !path.exists() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    let level = Rc::new(crate::map::read(path).unwrap());
    let doors = crate::door::doors(&level);
    let i = doors.iter().position(|d| !crate::door::breaking(d).debris.is_empty()).expect("a door with pieces");
    let record = level.dynamic_objects.dynamic_objects.iter().find_map(|d| match &d.kind {
        crate::map::DynamicObjectKind::RepeatableTouchplate { attachments, unknown2, .. } if d.section_name == doors[i].name => Some((attachments.clone(), (unknown2[0], unknown2[1]))),
        _ => None,
    }).unwrap();
    for count in crate::debris::COUNTS {
        let world = CollisionWorld::from_map(&level, Params::default());
        let mut sim = Sim::new(level.clone(), world, config(), None, Vec::new());
        sim.debris_count = count;
        let at = sim.doors[i].center(0.0);
        let n = sim.doors[i].normal();
        let from = [at[0] + n[0] * 5.0, at[1] + n[1] * 5.0, at[2] + n[2] * 5.0];
        sim.spawn_debris(i, 0.0, from, 100, 11, count);
        assert_eq!(sim.debris.len(), count as usize);
        for (k, p) in sim.debris.iter().enumerate() {
            assert_eq!(p.model, record.0[k % record.0.len()]);
            assert_eq!(p.hidden, crate::util::find_named(std::path::Path::new("data/model"), &p.model).is_none());
            assert!(p.scale >= record.1.0 && p.scale <= record.1.1, "{} {:?}", p.scale, record.1);
        }
    }
}

#[test]
fn a_new_round_forgets_what_the_gadgets_did_to_the_doors() {
    for rule in [true, false] {
        let Some(mut sim) = room(Toughness::Heavy) else { return };
        sim.door_destroyed = rule;
        sim.gadgets.locked = vec![0];
        sim.mark_start();
        charge(&mut sim, 0, "Breaching Charge");
        assert!(sim.gadgets.blown.contains(&0) && sim.gadgets.locked.is_empty());
        let mine = Placed { kind: ChargeKind::C4, pos: [500.0, 1.0, 500.0], facing: [0.0, 0.0, 1.0], normal: [0.0, 1.0, 0.0], door: None, by: 0, record: "C4".into(), model: None, leaf: None, id: 0, set_at: 0.0 };
        sim.gadgets.placed.push(mine);
        sim.gadgets.set_hold(0, Some(crate::gadget::Hold { target: crate::gadget::Target::Lock(0), elapsed: 1.0, duration: 4.0 }));
        sim.new_round(3);
        let now = (sim.gadgets.blown.len(), sim.gadgets.locked.clone(), sim.gadgets.placed.len(), sim.gadgets.hold_of(0).is_some());
        assert_eq!(now, if rule { (0, vec![0], 0, false) } else { (1, vec![], 1, true) }, "with the rule {rule}");
    }
}

/// What a door has left, whether its leaf is gone and whether it was kicked are part of what two games must agree on
#[test]
fn a_doors_damage_is_in_the_checksum_under_the_rule() {
    let mut sim = {
        let world = CollisionWorld::floor_with_door(0.0, 3000.0, &[], ([-50.0, 0.0, -2.0], [50.0, 200.0, 2.0]));
        Sim::new(Rc::new(crate::demo::map()), world, config(), None, Vec::new())
    };
    let open = DoorState { open: 1.0, opening: true, ..DoorState::default() };
    let changed = [DoorState { points: Some((70, 57)), ..open }, DoorState { points: Some((70, 45)), ..open }, DoorState { gone: true, ..open }, DoorState { fast: true, ..open }];
    for rule in [true, false] {
        sim.door_destroyed = rule;
        sim.door_states = vec![open];
        let mut sums = vec![sim.checksum()];
        for s in changed {
            sim.door_states = vec![s];
            sums.push(sim.checksum());
        }
        sums.sort_unstable();
        sums.dedup();
        assert_eq!(sums.len(), if rule { changed.len() + 1 } else { 1 }, "with the rule {rule}");
    }
}

/// A client that comes in after a door was destroyed finds its pieces where they are by now; one that was there has them once
#[test]
fn a_client_that_comes_late_finds_a_doors_pieces_where_they_are() {
    let (Some(mut sim), Some(mut client)) = (room(Toughness::Heavy), room(Toughness::Heavy)) else { return };
    for sim in [&mut sim, &mut client] {
        sim.door_breaking[0].debris = vec!["woodwarmdkcnr1.qob".into()];
    }
    charge(&mut sim, 0, "Breaching Charge");
    for _ in 0..40 {
        sim.tick(&[Input::default()], TICK);
    }
    let places = |sim: &Sim| sim.debris.iter().map(|p| p.pos).collect::<Vec<_>>();
    assert!(!sim.debris.is_empty());
    let snap = crate::net::proto::Snapshot::capture(&sim, 1, 0, 0);
    snap.apply(&mut client, 0);
    let (there, here) = (places(&sim), places(&client));
    assert_eq!(there.len(), here.len());
    assert!(there.iter().zip(&here).all(|(a, b)| dist3(*a, *b) < 30.0), "{there:?} {here:?}");
    snap.apply(&mut client, 0);
    assert_eq!(places(&client), here, "told again, it throws no more and moves none");
    // A new round has the door back, and none of its pieces
    sim.mark_start();
    sim.set_door_gone(0, false);
    sim.new_round(4);
    crate::net::proto::Snapshot::capture(&sim, 2, 0, 0).apply(&mut client, 0);
    assert!(client.debris.is_empty() && client.door_throws.is_empty());
}
