//! What breaks a vehicle, and what is heard of it

use super::*;
use crate::combat::Facing;
use crate::sim::{Occupant, Shooter};

/// The boxes of the test car's wheels, front first: each a little out of its side
fn wheels() -> Vec<Hull> {
    [[-110.0, 180.0], [90.0, 180.0], [90.0, -260.0], [-110.0, -260.0]]
        .map(|[x, z]| Hull::of_box([x, 0.0, z], [x + 20.0, 80.0, z + 80.0]))
        .to_vec()
}

/// The test car with an engine box behind its front and four wheels
fn breakable(steps: Vec<CarStep>, passengers: &[&str], armor: f32) -> Def {
    let mut d = def(steps, passengers);
    d.spec.armor = armor;
    d.spec.tire_armor = 100.0;
    d.spec.engines = vec![([-50.0, 100.0, 200.0], [50.0, 150.0, 280.0])];
    d.spec.wheels = vec![Default::default(); 4];
    d.spec.hit_sound = "C_HIT.WAV".into();
    d.wheels = wheels();
    d
}

/// The car alone, the game's gunfire chart in force and what breaks it on. None without the chart.
fn range(d: Def) -> Option<Sim> {
    let gunfire = crate::gfcm::read(std::path::Path::new("data/kit/gfcm.txt")).ok()?;
    let mut sim = yard(Vec::new());
    sim.gunfire = Some(gunfire);
    sim.set_vehicle_damage_rule(true);
    sim.add_vehicle(d);
    Some(sim)
}

/// A round of the player's from 500 left of the car's side at height `y`, `z` along it
fn side_round(sim: &mut Sim, y: f32, z: f32) -> Vec<Event> {
    let mut ev = Vec::new();
    sim.bullet([-600.0, y, z], [1.0, 0.0, 0.0], Shooter::Player(0), &mut ev);
    ev
}

fn sounds(events: &[Event]) -> Vec<String> {
    events.iter().filter_map(|e| match e {
        Event::Sound { name, .. } | Event::HitSound { name, .. } => Some(name.to_ascii_lowercase()),
        _ => None,
    }).collect()
}

fn heard(events: &[Event], name: &str) -> usize {
    sounds(events).iter().filter(|n| *n == name).count()
}

#[test]
fn a_round_through_a_face_into_the_engine_takes_its_points_and_nine_of_them_stop_it() {
    let Some(mut sim) = range(breakable(at_speed(300.0), &[], 1.0)) else { return };
    let ev = side_round(&mut sim, 120.0, 240.0);
    let left = sim.cars[0].engines[0];
    assert!(left < 9, "{left}");
    assert_eq!(heard(&ev, "c_hit.wav"), 1);
    let mut all = ev;
    for _ in 0..20 {
        all.extend(side_round(&mut sim, 120.0, 240.0));
    }
    assert!(sim.cars[0].engine_dead());
    // What the smoke is drawn from: the middle of the engine box as the car stands, and the way it faces
    let car = &sim.cars[0];
    let (a, b) = car.def.spec.engines[0];
    let middle = car.pose.world(std::array::from_fn(|k| (a[k] + b[k]) * 0.5));
    assert_eq!(sim.dead_engines(), [(0, middle, car.pose.turn([0.0, 0.0, 1.0]))]);
    // Its hiss is the smoke's, which goes on for as long as the smoke
    assert_eq!(heard(&all, "l_mstm.wav"), 0);
    let ev = run(&mut sim, 0.2);
    assert!(logged(&ev, "braking (engine_dead)"), "{:?}", sim.cars[0].state);
}

#[test]
fn a_round_weaker_than_the_armor_leaves_the_engine_whole() {
    let Some(mut sim) = range(breakable(Vec::new(), &[], 1.0e7)) else { return };
    let ev = side_round(&mut sim, 120.0, 240.0);
    assert_eq!(sim.cars[0].engines, [9]);
    // It still strikes the car
    assert_eq!(heard(&ev, "c_hit.wav"), 1);
}

#[test]
fn a_round_into_a_wheel_before_the_body_bursts_it_and_both_front_wheels_stop_the_car() {
    let Some(mut sim) = range(breakable(Vec::new(), &[], 1.0)) else { return };
    let ev = side_round(&mut sim, 40.0, 220.0);
    assert_eq!(sim.cars[0].burst, [true, false, false, false]);
    assert_eq!(heard(&ev, "c_tire.wav"), 1);
    // Burst once
    assert_eq!(heard(&side_round(&mut sim, 40.0, 220.0), "c_tire.wav"), 0);
    let ev = run(&mut sim, 0.3);
    assert!(!logged(&ev, "braking"), "{:?}", sim.cars[0].state);
    // The other front wheel, from its own side
    let mut ev = Vec::new();
    sim.bullet([600.0, 40.0, 220.0], [-1.0, 0.0, 0.0], Shooter::Player(0), &mut ev);
    assert_eq!(sim.cars[0].burst, [true, true, false, false]);
    let ev = run(&mut sim, 0.3);
    assert!(logged(&ev, "braking (tires)"), "{:?}", sim.cars[0].state);
}

#[test]
fn a_wheel_needs_a_round_stronger_than_its_tire_armor_and_a_face_behind_it() {
    let Some(mut sim) = range({
        let mut d = breakable(Vec::new(), &[], 1.0);
        d.spec.tire_armor = 1.0e7;
        d
    }) else { return };
    side_round(&mut sim, 40.0, 220.0);
    assert_eq!(sim.cars[0].burst, [false; 4]);
    // With no face on the line the boxes are not tried
    let Some(mut sim) = range({
        let mut d = breakable(Vec::new(), &[], 1.0);
        d.hull.faces.clear();
        d
    }) else { return };
    side_round(&mut sim, 40.0, 220.0);
    side_round(&mut sim, 120.0, 240.0);
    assert_eq!((sim.cars[0].burst.clone(), sim.cars[0].engines.clone()), (vec![false; 4], vec![9]));
}

#[test]
fn a_wheel_behind_the_face_struck_is_not_burst() {
    let Some(mut sim) = range({
        let mut d = breakable(Vec::new(), &[], 1.0);
        d.wheels[0] = Hull::of_box([-60.0, 0.0, 180.0], [-40.0, 80.0, 260.0]);
        d
    }) else { return };
    side_round(&mut sim, 40.0, 220.0);
    assert_eq!(sim.cars[0].burst, [false; 4]);
}

#[test]
fn a_round_on_the_fuel_destroys_it_and_it_explodes() {
    let Some(mut sim) = range({
        let mut d = breakable(Vec::new(), &[], 1.0);
        for f in &mut d.hull.faces {
            f.explodes = true;
        }
        d
    }) else { return };
    let ev = side_round(&mut sim, 40.0, -100.0);
    assert!(sim.cars[0].destroyed);
    assert!(ev.iter().any(|e| matches!(e, Event::Blast { .. })), "{:?}", sounds(&ev));
    // The boxes are not tried: the fuel is what was struck
    let Some(mut sim) = range({
        let mut d = breakable(Vec::new(), &[], 1.0e7);
        for f in &mut d.hull.faces {
            f.explodes = true;
        }
        d
    }) else { return };
    side_round(&mut sim, 40.0, -100.0);
    assert!(!sim.cars[0].destroyed);
}

/// A round on the fuel of a car whose first fuel group's box is `size` on each side
fn burning(size: V3, rule: bool, ai: bool) -> Option<(Sim, Vec<Event>)> {
    let mut sim = range({
        let mut d = breakable(Vec::new(), &[], 1.0);
        for f in &mut d.hull.faces {
            f.explodes = true;
        }
        d.hull.fuel_box = Some(([0.0, 50.0, 100.0], [size[0], 50.0 + size[1], 100.0 + size[2]]));
        d
    })?;
    sim.objective_objects = rule;
    sim.players[0].ai_played = ai;
    let ev = side_round(&mut sim, 40.0, -100.0);
    Some((sim, ev))
}

fn pictured(ev: &[Event]) -> Vec<f32> {
    ev.iter().filter_map(|e| match e { Event::Blast { scale, .. } => Some(*scale), _ => None }).collect()
}

#[test]
fn the_fuels_explosion_goes_by_the_size_of_its_box() {
    for (size, want) in [([80.0, 40.0, 80.0], 1.0), ([100.0, 100.0, 100.0], 1.0), ([100.0, 101.0, 100.0], 2.0)] {
        for ai in [false, true] {
            let Some((sim, ev)) = burning(size, true, ai) else { return };
            assert!(sim.cars[0].destroyed);
            assert_eq!(pictured(&ev), [want], "{size:?} ai {ai}");
        }
    }
}

#[test]
fn its_pieces_have_no_model_and_start_about_the_middle_of_that_box() {
    let Some((sim, _)) = burning([80.0, 40.0, 80.0], true, false) else { return };
    assert_eq!(sim.debris.len(), usize::from(sim.debris_count));
    let names: Vec<&str> = sim.debris.iter().map(|p| p.model.as_str()).collect();
    let wanted: Vec<String> = (0..names.len()).map(|k| format!("wdoorchunk{}.sob", k % 4)).collect();
    assert_eq!(names, wanted);
    let middle = sim.cars[0].pose.world([40.0, 70.0, 140.0]);
    for p in &sim.debris {
        assert!(p.hidden && p.scale == 1.0, "{p:?}");
        let off = [0, 1, 2].map(|k| p.pos[k] - middle[k]);
        assert!(off[0].abs() <= 100.0 && (0.0..=200.0).contains(&off[1]) && off[2].abs() <= 100.0, "{off:?}");
    }
}

#[test]
fn by_an_older_recordings_rules_every_fuel_explodes_large_and_throws_nothing() {
    let Some((sim, ev)) = burning([80.0, 40.0, 80.0], false, false) else { return };
    assert!(sim.debris.is_empty());
    let Some((_, small)) = burning([100.0, 101.0, 100.0], false, false) else { return };
    assert_eq!(pictured(&ev), pictured(&small));
}

fn blow(sim: &mut Sim, at: V3, by: Occupant) -> Vec<Event> {
    let mut ev = Vec::new();
    sim.blast(at, by, None, "Grenade", None, None, &mut ev);
    ev
}

const NOBODY: Occupant = Occupant { slot: usize::MAX, joined: 0 };

#[test]
fn a_blast_in_kill_range_of_its_centre_destroys_it_and_bursts_the_near_sides_tires() {
    for (at, burst) in [
        ([250.0, 100.0, 0.0], [false, true, true, false]),
        ([-250.0, 100.0, 0.0], [true, false, false, true]),
        ([0.0, 100.0, 420.0], [true, true, false, false]),
        ([0.0, 100.0, -420.0], [false, false, true, true]),
    ] {
        let Some(mut sim) = range(breakable(at_speed(300.0), &[], 1.0e7)) else { return };
        let ev = blow(&mut sim, at, NOBODY);
        assert!(sim.cars[0].destroyed, "{at:?}");
        assert_eq!(sim.cars[0].burst, burst, "{at:?}");
        assert_eq!(heard(&ev, "c_tire.wav"), 2);
    }
}

#[test]
fn a_blast_far_off_or_behind_a_wall_leaves_it_whole() {
    let Some(mut sim) = range(breakable(Vec::new(), &[], 1.0)) else { return };
    blow(&mut sim, [3000.0, 100.0, 0.0], NOBODY);
    assert!(!sim.cars[0].destroyed);
    let Some(mut sim) = range(breakable(Vec::new(), &[], 1.0)) else { return };
    sim.world.add_wall(350.0, 1000.0, 1000.0);
    blow(&mut sim, [0.0, 100.0, 420.0], NOBODY);
    assert!(!sim.cars[0].destroyed);
}

#[test]
fn an_operatives_blast_and_an_ai_mans_break_it_alike() {
    let mut seen = Vec::new();
    for slot in [0, usize::MAX] {
        let Some(mut sim) = range(breakable(Vec::new(), &[], 1.0)) else { return };
        let by = if slot == 0 { sim.occupant(0) } else { NOBODY };
        blow(&mut sim, [250.0, 100.0, 0.0], by);
        seen.push((sim.cars[0].destroyed, sim.cars[0].burst.clone()));
    }
    assert_eq!(seen[0], seen[1]);
    assert!(seen[0].0);
}

#[test]
fn without_the_rule_nothing_breaks() {
    let Some(mut sim) = range(breakable(Vec::new(), &[], 1.0)) else { return };
    sim.set_vehicle_damage_rule(false);
    side_round(&mut sim, 120.0, 240.0);
    side_round(&mut sim, 40.0, 220.0);
    blow(&mut sim, [250.0, 100.0, 0.0], NOBODY);
    let car = &sim.cars[0];
    assert_eq!((car.engines.clone(), car.burst.clone(), car.destroyed), (vec![9], vec![false; 4], false));
}

#[test]
fn saying_the_rule_again_before_each_tick_mends_nothing() {
    let Some(mut sim) = range(breakable(Vec::new(), &[], 1.0)) else { return };
    side_round(&mut sim, 40.0, 220.0);
    for _ in 0..3 {
        sim.set_vehicle_rule(true);
        sim.set_vehicle_damage_rule(true);
        run(&mut sim, TICK);
    }
    assert_eq!(sim.cars[0].burst, [true, false, false, false]);
}

#[test]
fn a_car_whose_engine_is_dead_before_it_starts_does_not_start_and_lets_its_men_out() {
    let mut sim = yard(vec![man("A", [-190.0, 0.0, 100.0]), man("B", [-900.0, 0.0, 100.0])]);
    sim.set_vehicle_damage_rule(true);
    sim.add_vehicle(breakable(straight(5000.0), &["A", "B"], 1.0));
    run(&mut sim, 0.2);
    assert_eq!(sim.cars[0].seats[0], Some(0));
    sim.cars[0].engines[0] = 0;
    let ev = run(&mut sim, 0.5);
    assert!(!logged(&ev, "started") && logged(&ev, "passenger_out"));
    assert_eq!((sim.cars[0].state, sim.cars[0].seats[0]), (State::Stopped(Why::EngineDead), None));
}

#[test]
fn a_destroyed_car_stops_for_good_and_its_living_get_out() {
    let mut sim = manned(at_speed(300.0));
    sim.set_vehicle_damage_rule(true);
    run(&mut sim, 4.0);
    sim.cars[0].destroyed = true;
    let ev = run(&mut sim, 3.0);
    assert!(logged(&ev, "braking (destroyed)") && logged(&ev, "passenger_out"));
    assert_eq!(sim.cars[0].state, State::Stopped(Why::Destroyed));
}

#[test]
fn a_damaged_model_the_game_has_takes_the_place_of_the_whole_one() {
    let mut d = breakable(Vec::new(), &[], 1.0);
    d.wreck = Some(Hull::of_box([-100.0, 0.0, -300.0], [100.0, 90.0, 300.0]));
    let mut car = Car::new(Rc::new(d), Vec::new());
    assert_eq!(car.hull().max[1], 250.0);
    car.destroyed = true;
    assert_eq!(car.hull().max[1], 90.0);
    assert!(car.ray([-600.0, 150.0, 0.0], [1.0, 0.0, 0.0], |_| false).is_none());
}

#[test]
fn a_destroyed_car_and_a_burst_wheel_are_drawn_with_their_damaged_models() {
    let mut d = breakable(Vec::new(), &[], 1.0);
    (d.spec.model, d.spec.damaged) = ("whole.rob".into(), "wreck.rob".into());
    d.spec.wheels[1] = crate::vehicle::Wheel { model: "wheel.qob".into(), damaged: "flat.qob".into(), ..Default::default() };
    let mut car = Car::new(Rc::new(d), Vec::new());
    assert_eq!((car.body_model(), car.wheel_model(1)), ("whole.rob", "wheel.qob"));
    (car.destroyed, car.burst[1]) = (true, true);
    assert_eq!((car.body_model(), car.wheel_model(1)), ("wreck.rob", "flat.qob"));
}

#[test]
fn it_squeals_as_it_starts_and_on_each_new_path_but_not_when_it_avoids_men() {
    for (avoids, squeals) in [(false, 2), (true, 0)] {
        let mut sim = yard(vec![man("N", [-190.0, 0.0, 100.0])]);
        let mut d = breakable(vec![CarStep::PatrolPath(vec![[0.0, 0.0, 300.0]]), CarStep::PatrolPath(vec![[0.0, 0.0, 900.0]])], &["N"], 1.0);
        d.record.drive.avoids_humans = avoids;
        sim.add_vehicle(d);
        let ev = run(&mut sim, 14.0);
        assert_eq!(heard(&ev, "a_squeal.wav"), squeals, "avoids {avoids}");
    }
}

#[test]
fn it_brakes_audibly_at_its_final_stop_with_a_living_driver_only() {
    let mut sim = manned(straight(600.0));
    sim.cars.clear();
    sim.add_vehicle(breakable(straight(600.0), &["N"], 1.0));
    assert_eq!(heard(&run(&mut sim, 12.0), "a_vcrbr.wav"), 1);
    let mut sim = manned(at_speed(300.0));
    sim.cars.clear();
    sim.add_vehicle(breakable(at_speed(300.0), &["N"], 1.0));
    run(&mut sim, 4.0);
    fall(&mut sim, 0);
    assert_eq!(heard(&run(&mut sim, 6.0), "a_vcrbr.wav"), 0);
}

#[test]
fn a_driver_killed_from_ahead_or_behind_leans_on_the_horn() {
    for (from, horn) in [(Facing::Front, true), (Facing::Back, true), (Facing::Left, false), (Facing::Right, false)] {
        let mut sim = manned(at_speed(300.0));
        run(&mut sim, 1.0);
        fall(&mut sim, 0);
        sim.fell(0, from);
        run(&mut sim, 1.0);
        assert_eq!(sim.cars[0].horn, horn, "{from:?}");
    }
}

#[test]
fn the_running_sound_loops_from_start_to_stop_and_the_horn_from_when_he_leans_on_it() {
    let mut sim = yard(vec![man("N", [-190.0, 0.0, 100.0])]);
    let mut d = breakable(at_speed(300.0), &["N"], 1.0);
    (d.spec.run_sound, d.spec.min_distance, d.spec.max_distance) = ("L_V2ton.wav".into(), 1000.0, 10000.0);
    sim.add_vehicle(d);
    let on = |sim: &Sim| sim.vehicle_loops().into_iter().filter(|l| l.on).map(|l| (l.horn, l.name.to_ascii_lowercase(), l.range)).collect::<Vec<_>>();
    assert_eq!(on(&sim), []);
    run(&mut sim, 4.0);
    let runs = (false, "l_v2ton.wav".to_string(), (1000.0, 10000.0));
    assert_eq!(on(&sim), [runs.clone()]);
    fall(&mut sim, 0);
    sim.fell(0, Facing::Front);
    run(&mut sim, TICK * 2.0);
    // The horn meant for a truck with this engine's sound
    let horn = (true, "l_vhrn3.wav".to_string(), (1000.0, 10000.0));
    assert_eq!(on(&sim), [runs, horn.clone()]);
    run(&mut sim, 8.0);
    assert_eq!(on(&sim), [horn]);
}

#[test]
fn another_engines_sound_has_the_other_horn() {
    let mut sim = manned(at_speed(300.0));
    run(&mut sim, TICK);
    sim.cars[0].horn = true;
    assert!(sim.vehicle_loops().iter().any(|l| l.horn && l.on && l.name == "l_vhrn1.wav"));
}

#[test]
fn a_client_sees_what_is_broken() {
    let mut server = manned(straight(3000.0));
    let mut client = manned(straight(3000.0));
    for sim in [&mut server, &mut client] {
        sim.cars.clear();
        sim.add_vehicle(breakable(straight(3000.0), &["N"], 1.0));
    }
    run(&mut server, 1.0);
    let car = &mut server.cars[0];
    (car.engines[0], car.burst[1], car.destroyed, car.horn) = (0, true, true, true);
    let snap = crate::net::proto::Snapshot::capture(&server, 1, 0, 0);
    snap.apply(&mut client, 0);
    let c = &client.cars[0];
    assert_eq!((c.engine_dead(), c.burst.clone(), c.destroyed, c.horn), (true, vec![false, true, false, false], true, true));
    assert_eq!(client.world.blockers, server.world.blockers);
}

#[test]
fn a_broken_car_sums_differently_and_a_whole_one_as_before() {
    let mut sim = manned(straight(3000.0));
    let whole = sim.checksum();
    sim.cars[0].engines = vec![9];
    sim.cars[0].burst = vec![false; 4];
    assert_eq!(sim.checksum(), whole);
    sim.cars[0].burst[2] = true;
    assert_ne!(sim.checksum(), whole);
}

#[test]
fn the_games_fuel_trucks_and_wheels_read() {
    let textures = crate::cxp::TextureProperties::load_or_warn();
    let record = |file: &str| Vehicle { drive: Drive { car: true, file: file.into(), ..Drive::default() }, ..def(Vec::new(), &[]).record };
    let Ok(truck) = read_def(record("russianMilitaryTruck.vcl"), &textures) else { return };
    assert!(truck.hull.faces.iter().any(|f| f.explodes), "no fuel on the military truck");
    let (lo, hi) = truck.hull.fuel_box.expect("the fuel's box");
    assert_eq!([0, 1, 2].map(|k| (hi[k] - lo[k]).round()), [80.0, 40.0, 80.0]);
    assert_eq!(truck.wheels.len(), truck.spec.wheels.len());
    assert!(truck.wheels.iter().all(|w| w.max[1] > w.min[1]));
    // Damaged models the game has not got leave the whole ones drawn
    assert!(truck.wreck.is_none(), "none.rob is not in the game");
    assert_eq!(truck.spec.damaged, truck.spec.model);
    assert!(truck.spec.wheels.iter().all(|w| w.damaged == w.model));
    let bus = read_def(record("school_bus.vcl"), &textures).unwrap();
    assert!(bus.hull.faces.iter().all(|f| !f.explodes));
}

/// The bus of M50 struck by the same rounds from the same places, fired by `by`: what is left of it
fn struck_bus(by_ai: bool) -> Option<(Vec<i32>, Vec<bool>)> {
    let mut sim = bt04()?;
    sim.set_vehicle_damage_rule(true);
    let n = sim.npcs.iter().position(|n| n.mind.is_some() && n.weapon.is_some() && n.name != "N").unwrap();
    let ammo = {
        let chars = sim.characters.as_ref().unwrap();
        chars.weapons[sim.npcs[n].weapon.unwrap()].1.ammo.clone().unwrap()
    };
    // The same round in the player's hands, and in the AI man's
    let shooter = if by_ai { Shooter::Character(n) } else {
        let held = sim.characters.as_ref().unwrap().weapons[sim.npcs[n].weapon.unwrap()].1.clone();
        sim.players[0].arms.held = vec![crate::sim::arms::Held { ammo: held.magazine, reserve: 0, mode: crate::weapon::Mode::Single, spare: 0, left: None, mags: Default::default(), weapon: Rc::new(held) }];
        Shooter::Player(0)
    };
    assert!(sim.gunfire.as_ref().unwrap().ammo(&ammo, false).is_some());
    // Armor any round of his gets through
    let mut d = (*sim.cars[0].def).clone();
    (d.spec.armor, d.spec.tire_armor) = (1.0, 1.0);
    sim.cars[0].def = Rc::new(d);
    let lines: Vec<(V3, V3)> = {
        let car = &sim.cars[0];
        let (a, b) = car.def.spec.engines[0];
        let engine: V3 = std::array::from_fn(|k| (a[k] + b[k]) / 2.0);
        let wheel = &car.def.wheels[0];
        let tire: V3 = std::array::from_fn(|k| (wheel.min[k] + wheel.max[k]) / 2.0);
        vec![([engine[0], engine[1], engine[2] + 900.0], engine), ([tire[0] - 300.0, tire[1] + 10.0, tire[2] + 120.0], tire)]
            .into_iter().map(|(from, to)| (car.pose.world(from), car.pose.world(to))).collect()
    };
    for (from, to) in lines {
        let d: V3 = std::array::from_fn(|k| to[k] - from[k]);
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let mut ev = Vec::new();
        sim.bullet(from, d.map(|v| v / len), shooter, &mut ev);
    }
    Some((sim.cars[0].engines.clone(), sim.cars[0].burst.clone()))
}

#[test]
fn on_m50_an_ai_mans_round_breaks_the_bus_as_the_players_does() {
    let (Some(player), Some(ai)) = (struck_bus(false), struck_bus(true)) else { return };
    assert_eq!(player, ai);
    assert!(player.0[0] < 9 || player.1[0], "{player:?}");
}

// A team that fired for good at the guards in an armoured truck never went on with its plan (M30)
#[test]
fn a_man_seated_behind_armor_no_round_gets_through_is_no_target_and_one_behind_thin_metal_is() {
    let behind = |armor: f32, faces: bool| -> Option<bool> {
        let gunfire = crate::gfcm::read(std::path::Path::new("data/kit/gfcm.txt")).ok()?;
        let mut sim = yard(vec![man("Driver", [0.0; 3])]);
        sim.gunfire = Some(gunfire);
        let mut d = breakable(Vec::new(), &["Driver"], armor);
        if !faces {
            d.hull.faces.clear();
        }
        sim.add_vehicle(d);
        let (eye, aim) = ([-600.0, 150.0, 0.0], [0.0, 150.0, 0.0]);
        assert!(!sim.behind_armor(0, 0, eye, aim), "he is not aboard yet");
        sim.npcs[0].seated = true;
        sim.cars[0].seats[0] = Some(0);
        Some(sim.behind_armor(0, 0, eye, aim))
    };
    let Some(thick) = behind(1.0e7, true) else { return };
    assert!(thick);
    assert_eq!(behind(1.0, true), Some(false));
    assert_eq!(behind(1.0e7, false), Some(false), "an open side");
}
