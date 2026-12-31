//! Objects and put-down devices coming down when what they stand on is destroyed

use std::rc::Rc;

use super::device_break::DeviceModel;
use super::fall::{bounding_sphere, boxes_meet, FallsFrom};
use super::map_objects::{box_body, ObjectState};
use super::*;
use crate::equipment::DropKind;
use crate::gadget::Puck;
use crate::mapobject::MapObject;

/// The model box of every thing here: 60 by 40 by 40, its origin on its base
const BOX: (V3, V3) = ([-30.0, 0.0, -20.0], [30.0, 40.0, 20.0]);

/// A floor at 0 with a box standing at each of `things`, of its toughness, and a man well off
fn room(things: &[(V3, &str)]) -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::flat_floor(0.0, 3000.0);
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([0.0, 0.0, -2000.0]);
    sim.map_objects = true;
    sim.objects_break = true;
    sim.objects_fall = true;
    for &(at, toughness) in things {
        let mut o = MapObject::default();
        o.at = crate::gadget::turned_matrix(at, [0.0, 0.0, 0.0, 1.0]);
        o.walk = crate::mapobject::Shape::Box;
        o.ray = crate::mapobject::Shape::Box;
        o.toughness = toughness.into();
        o.broken_toughness = toughness.into();
        o.material = "NONE".into();
        o.broken_at = Some(o.at);
        sim.world.add_objects(vec![box_body(&o, BOX)]);
        sim.object_states.push(ObjectState::whole(toughness, [Some(BOX); 2]));
        sim.objects.push(o);
    }
    sim.device_models.insert("puck.sob".into(), Some(Rc::new(DeviceModel { bounds: ([-5.0, 0.0, -5.0], [5.0, 4.0, 5.0]), faces: Vec::new(), foot: [2.0, 0.0, 0.0] })));
    sim
}

/// A sensor standing on a level face at `at`
fn sensor(sim: &mut Sim, at: V3) {
    let mut p = Puck::sensor(at, 0);
    p.model = Some("puck.sob".into());
    sim.gadgets.pucks.push(p);
}

/// Object `k` destroyed by a blast
fn destroy(sim: &mut Sim, k: usize) {
    let mut ev = Vec::new();
    let by = sim.occupant(0);
    sim.harm_object(k, 1000, [0.0; 3], false, by, &mut ev);
}

fn run(sim: &mut Sim, ticks: usize) {
    for _ in 0..ticks {
        let mut ev = Vec::new();
        sim.fall_tick(TICK, &mut ev);
        sim.drop_gone_objects();
    }
}

/// How high object `k` stands
fn height(sim: &Sim, k: usize) -> f32 {
    sim.object_matrix(k, sim.object_stage(k) == 1)[13]
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn what_stands_on_a_destroyed_thing_falls_to_the_floor_by_the_originals_fall() {
    let mut sim = room(&[([0.0, 1000.0, 0.0], "medium"), ([0.0, 1040.0, 0.0], "medium")]);
    destroy(&mut sim, 0);
    run(&mut sim, 1);
    assert_eq!(height(&sim, 1), 1040.0, "the first tick moves nothing: its speed is nil");
    run(&mut sim, 2);
    let (mut y, mut v) = (1040.0f32, 0.0f32);
    for _ in 0..3 {
        y += v * TICK;
        v += -980.0 * TICK - 0.5 * v * TICK;
    }
    assert!(near(height(&sim, 1), y), "{} {y}", height(&sim, 1));
    run(&mut sim, 600);
    assert!(near(height(&sim, 1), 0.0), "{}", height(&sim, 1));
    assert!(!sim.object_falling(1));
}

#[test]
fn breaking_alone_starts_no_fall_and_nor_does_anything_under_the_old_rule() {
    for rule in [true, false] {
        let mut sim = room(&[([0.0, 0.0, 0.0], "medium"), ([0.0, 40.0, 0.0], "medium")]);
        sim.objects_fall = rule;
        let mut ev = Vec::new();
        let by = sim.occupant(0);
        sim.harm_object(0, 30, [0.0; 3], false, by, &mut ev);
        assert_eq!(sim.object_stage(0), 1);
        run(&mut sim, 60);
        assert_eq!(height(&sim, 1), 40.0);
        if !rule {
            destroy(&mut sim, 0);
            run(&mut sim, 60);
            assert_eq!(height(&sim, 1), 40.0);
        }
    }
}

#[test]
fn only_what_is_over_it_and_within_its_box_grown_by_five_falls() {
    let mut sim = room(&[
        ([0.0, 500.0, 0.0], "medium"),
        ([34.0, 540.0, 0.0], "medium"),
        ([36.0, 540.0, 100.0], "medium"),
        ([0.0, 460.0, 0.0], "medium"),
    ]);
    destroy(&mut sim, 0);
    run(&mut sim, 30);
    assert!(height(&sim, 1) < 540.0, "its place is 34 off along x, within 35");
    assert_eq!(height(&sim, 2), 540.0, "off to the side");
    assert_eq!(height(&sim, 3), 460.0, "under it");
}

#[test]
fn a_stack_comes_down_from_the_bottom_up_where_the_lower_one_steps_first() {
    // The lower of the two comes later in the map's file, so it is stepped first
    let mut sim = room(&[([0.0, 0.0, 0.0], "medium"), ([0.0, 80.0, 0.0], "medium"), ([0.0, 40.0, 0.0], "medium")]);
    destroy(&mut sim, 0);
    run(&mut sim, 1);
    assert!(sim.object_falling(1) && sim.object_falling(2), "all start in the same moment");
    run(&mut sim, 300);
    assert!(near(height(&sim, 2), 0.0) && near(height(&sim, 1), 40.0), "{} {}", height(&sim, 2), height(&sim, 1));
}

#[test]
fn a_stack_whose_upper_one_steps_first_ends_with_both_on_the_floor() {
    let mut sim = room(&[([0.0, 0.0, 0.0], "medium"), ([0.0, 40.0, 0.0], "medium"), ([0.0, 80.0, 0.0], "medium")]);
    destroy(&mut sim, 0);
    run(&mut sim, 300);
    // It was already into the lower one's place in the tick that one landed
    assert!(near(height(&sim, 1), 0.0) && near(height(&sim, 2), 0.0), "{} {}", height(&sim, 1), height(&sim, 2));
}

#[test]
fn landing_is_a_hit_of_ten_on_the_fallen_thing_itself() {
    let mut sim = room(&[([0.0, 0.0, 0.0], "medium"), ([0.0, 40.0, 0.0], "medium"), ([200.0, 0.0, 0.0], "medium"), ([200.0, 40.0, 0.0], "light")]);
    destroy(&mut sim, 0);
    destroy(&mut sim, 2);
    run(&mut sim, 120);
    assert_eq!((sim.object_states[1].destroy, sim.object_states[1].break_points), (35, 20));
    assert_eq!(sim.object_stage(3), crate::collision::GONE, "a light one does not live through a landing");
}

#[test]
fn what_fell_and_is_broken_later_stays_where_it_landed() {
    let mut sim = room(&[([0.0, 0.0, 0.0], "medium"), ([0.0, 40.0, 0.0], "medium")]);
    destroy(&mut sim, 0);
    run(&mut sim, 120);
    let mut ev = Vec::new();
    let by = sim.occupant(0);
    sim.harm_object(1, 20, [0.0; 3], false, by, &mut ev);
    assert_eq!(sim.object_stage(1), 1);
    assert!(near(height(&sim, 1), 0.0), "{}", height(&sim, 1));
    assert!(sim.world.bullet_hit([0.0, 20.0, -300.0], [0.0, 0.0, 1.0], 1000.0).is_some_and(|h| h.thing == Some(1)), "struck where it lies");
}

#[test]
fn rays_and_men_meet_a_fallen_thing_where_it_lies() {
    let mut sim = room(&[([0.0, 200.0, 0.0], "medium"), ([0.0, 240.0, 0.0], "medium")]);
    destroy(&mut sim, 0);
    run(&mut sim, 200);
    let at = |sim: &Sim, y: f32| sim.world.bullet_hit([0.0, y, -300.0], [0.0, 0.0, 1.0], 1000.0).and_then(|h| h.thing);
    assert_eq!((at(&sim, 20.0), at(&sim, 260.0)), (Some(1), None));
    let shown = sim.object_matrix(1, false);
    assert!(near(shown[13], 0.0));
}

#[test]
fn a_sensor_on_a_destroyed_thing_comes_down_and_senses_from_its_new_place() {
    let mut sim = room(&[([0.0, 500.0, 0.0], "medium")]);
    sensor(&mut sim, [0.0, 540.0, 0.0]);
    destroy(&mut sim, 0);
    run(&mut sim, 200);
    let y = sim.gadgets.pucks[0].pos[1];
    // Its foot, at the height of its place, is on the floor
    assert!(near(y, 0.0), "{y}");
    assert_eq!(sim.gadgets.pucks[0].points, crate::gadget::DEVICE_POINTS - 10);
}

#[test]
fn a_destroyed_device_lets_what_stands_on_it_fall() {
    let mut sim = room(&[]);
    sensor(&mut sim, [0.0, 300.0, 0.0]);
    // Over its place
    sensor(&mut sim, [0.0, 304.0, 0.0]);
    let mut ev = Vec::new();
    sim.harm_puck(0, 30, [0.0; 3], &mut ev);
    run(&mut sim, 200);
    assert_eq!(sim.gadgets.pucks.len(), 1);
    assert!(sim.gadgets.pucks[0].pos[1] < 10.0);
}

/// The landings of `ticks` of falling, in the order they were told
fn landings(sim: &mut Sim, ticks: usize) -> Vec<String> {
    let mut out = Vec::new();
    for _ in 0..ticks {
        let mut ev = Vec::new();
        sim.fall_tick(TICK, &mut ev);
        out.extend(ev.into_iter().filter_map(|e| match e {
            Event::Log(line) if line.contains("landed") => Some(line.split_once(' ').expect("a time").1.to_string()),
            _ => None,
        }));
        sim.drop_gone_objects();
    }
    out
}

#[test]
fn in_one_tick_the_devices_step_first_the_newest_first_and_then_the_maps_objects_from_the_last() {
    let mut sim = room(&[([0.0, 0.0, 0.0], "medium"), ([0.0, 40.0, 0.0], "medium"), ([200.0, 0.0, 0.0], "medium"), ([200.0, 40.0, 0.0], "medium"), ([400.0, 0.0, 0.0], "medium")]);
    sim.objects[1].name = "first".into();
    sim.objects[3].name = "second".into();
    for by in 0..2 {
        sensor(&mut sim, [400.0 + 10.0 * by as f32 - 5.0, 40.0, 0.0]);
        sim.gadgets.pucks[by].by = by;
    }
    // All as high, falling from the same tick on
    sim.falls_from = FallsFrom::Thrown(1.0);
    for k in [0, 2, 4] {
        destroy(&mut sim, k);
    }
    let said = landings(&mut sim, 120);
    let who: Vec<&str> = said.iter().map(|l| l.split(" landed").next().expect("who")).collect();
    assert_eq!(who, ["remote Sensor of player 1", "remote Sensor of player 0", "object second", "object first"]);
}

/// Whether object 1 and the sensor have taken their first fall step (which moves nothing) in one tick after a table
/// with both was destroyed by `from`
fn stepped_after(from: FallsFrom) -> (bool, bool) {
    let mut sim = room(&[([0.0, 500.0, 0.0], "medium"), ([0.0, 540.0, 0.0], "medium")]);
    sensor(&mut sim, [20.0, 540.0, 0.0]);
    sim.falls_from = from;
    destroy(&mut sim, 0);
    sim.falls_from = FallsFrom::Man;
    run(&mut sim, 1);
    let speed = |f: Option<crate::gadget::Fall>| f.expect("falling").speed < 0.0;
    (speed(sim.object_states[1].fall), speed(sim.gadgets.pucks[0].fall))
}

#[test]
fn what_is_newer_than_the_cause_of_its_fall_takes_the_first_step_a_tick_later() {
    // A man stands after the devices and before the map's objects; a proximity mine goes off after all of them; a
    // grenade stands after what was put down since it was thrown
    assert_eq!(stepped_after(FallsFrom::Man), (true, false));
    assert_eq!(stepped_after(FallsFrom::Mine), (false, false));
    assert_eq!(stepped_after(FallsFrom::Thrown(1.0)), (true, true), "thrown after the sensor was put down");
    assert_eq!(stepped_after(FallsFrom::Thrown(-1.0)), (true, false), "thrown before it");
}

#[test]
fn a_grenades_blast_knows_when_the_grenade_was_thrown() {
    // The table goes by the blast itself; the sensor on it is put down before the throw or while the grenade lies there
    let waited = |put: f32| {
        let mut sim = room(&[([0.0, 500.0, 0.0], "medium")]);
        sensor(&mut sim, [20.0, 540.0, 0.0]);
        sim.gadgets.pucks[0].made = put;
        sim.time = 5.0;
        sim.falls_from = sim.thrown_at(3.0, TICK);
        destroy(&mut sim, 0);
        sim.gadgets.pucks[0].fall.expect("falling").wait
    };
    assert!(!waited(1.0), "put down before the throw");
    assert!(!waited(2.0 + TICK), "in the tick of the throw");
    assert!(waited(2.0 + 2.0 * TICK), "a tick after the throw");
    assert!(waited(4.0));
}

#[test]
fn a_thing_that_waited_steps_in_the_next_tick() {
    let mut sim = room(&[([0.0, 500.0, 0.0], "medium")]);
    sensor(&mut sim, [0.0, 540.0, 0.0]);
    destroy(&mut sim, 0);
    run(&mut sim, 2);
    assert!(sim.gadgets.pucks[0].fall.expect("falling").speed < 0.0);
}

#[test]
fn a_server_says_how_far_an_object_has_fallen() {
    let mut sim = room(&[([0.0, 200.0, 0.0], "medium")]);
    sim.apply_object_falls(&[(0, -200.0)]);
    assert_eq!(height(&sim, 0), 0.0);
    sim.apply_object_falls(&[]);
    assert_eq!(height(&sim, 0), 200.0);
    sim.apply_object_falls(&[(0, -200.0)]);
    sim.reset_objects();
    assert_eq!(height(&sim, 0), 200.0, "a new round has them where the map does");
}

#[test]
fn the_middle_of_a_models_points_is_found_as_the_original_finds_it() {
    let (c, r) = bounding_sphere(&[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [5.0, 20.0, 0.0]]);
    assert!((r - 11.404).abs() < 0.01 && (c[0] - 3.158).abs() < 0.01 && (c[1] - 9.12).abs() < 0.01 && c[2] == 0.0, "{c:?} {r}");
}

#[test]
fn two_turned_boxes_meet_or_miss() {
    let level = |at| crate::gadget::turned_matrix(at, [0.0, 0.0, 0.0, 1.0]);
    // Turned an eighth about y
    let (s, c) = (std::f32::consts::PI / 8.0).sin_cos();
    let turned = |at| crate::gadget::turned_matrix(at, [0.0, s, 0.0, c]);
    let cube = ([-10.0; 3], [10.0; 3]);
    assert!(boxes_meet((&level([0.0; 3]), cube), (&turned([23.0, 0.0, 0.0]), cube)));
    assert!(!boxes_meet((&level([0.0; 3]), cube), (&turned([25.0, 0.0, 0.0]), cube)));
    assert!(!boxes_meet((&level([0.0; 3]), cube), (&turned([20.0, 0.0, 20.0]), cube)), "apart only along the turned box's own axis");
}

#[test]
fn tm08s_box_lets_a_sensor_down() {
    let Ok(level) = crate::map::read(std::path::Path::new("data/map/tm08/tm08.map")) else {
        eprintln!("SKIPPED: no game data");
        return;
    };
    let level = Rc::new(level);
    let world = CollisionWorld::from_level(&*level, crate::collision::Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([0.0, 0.0, 0.0]);
    sim.objects_break = true;
    sim.objects_fall = true;
    sim.set_map_objects(true);
    let k = sim.objects.iter().position(|o| o.name.eq_ignore_ascii_case("302_dynbox")).expect("the box");
    let place = crate::mapobject::placed(&sim.objects[k].at, [0.0; 3]);
    assert!((0..3).all(|a| (place[a] - [31036.7, 34222.5, 33881.7][a]).abs() < 1.0), "{place:?}");
    let top = place[1] + sim.object_states[k].bounds[0].expect("its model").1[1];
    let mut p = Puck::sensor([place[0], top, place[2]], 0);
    p.model = Some("hbpuck.sob".into());
    sim.gadgets.pucks.push(p);
    destroy(&mut sim, k);
    run(&mut sim, 300);
    let y = sim.gadgets.pucks[0].pos[1];
    assert!(y < top - 20.0, "it came down from {top} to {y}");
    assert!(!sim.puck_falling(0), "and lies");
    let floor = sim.world.ground_at(place[0], place[2], top).expect("a floor under the box");
    assert!((y - floor).abs() < 10.0, "on the floor at {floor}, at {y}");
}
