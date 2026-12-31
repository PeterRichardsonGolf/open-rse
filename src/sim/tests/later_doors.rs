//! A later game's door (it goes by its clip's keys): what a man in its way does to it, and its sounds

use std::rc::Rc;
use std::sync::Arc;

use super::*;
use crate::door::{Leaf, Motion, Track};

const START: &str = "e_wdooro.wav";
const REST: &str = "e_wdoorc.wav";

/// A later door shut across x = 0 from its hinge at z = 0 to z = 100, opening toward +x in a second. The man played
/// stands before it at -x
fn swing() -> Sim {
    let level = Rc::new(crate::demo::map());
    let (lo, hi) = ([-2.0, 0.0, 0.0], [2.0, 200.0, 100.0]);
    let quarter = std::f32::consts::FRAC_PI_2;
    let mut world = CollisionWorld::floor_with_moving_door(0.0, 3000.0, &[], (lo, hi), Motion::Swing { angle: quarter });
    let (s, c) = (quarter / 2.0).sin_cos();
    let track = Track { places: Vec::new(), turns: vec![(0.0, [0.0, 0.0, 0.0, 1.0]), (1.0, [0.0, s, 0.0, c])], rest_sound: REST.into() };
    world.set_test_leaf_of(0, Arc::new(Leaf { bounds: (lo, hi), track: Some(track), ..Leaf::default() }));
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.doors[0].center_local = [0.0, 100.0, 50.0];
    sim.doors[0].open_sound = START.into();
    sim.doors[0].close_sound = START.into();
    sim.add_player([-120.0, 0.0, 50.0]);
    sim.double_doors = true;
    sim.animated_doors = true;
    sim.door_sounds = true;
    sim.god = true;
    sim
}

/// The man in `slot` presses use looking at the door
fn press(sim: &mut Sim, slot: usize) -> Vec<Event> {
    let (eye, at) = (sim.eye(slot), sim.doors[0].center(sim.door_states[0].open));
    let d = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let mut ev = Vec::new();
    sim.use_door(slot, [d[0] / len, d[1] / len, -d[2] / len], &mut ev);
    ev
}

fn wait(sim: &mut Sim, seconds: f32) -> Vec<Event> {
    (0..(seconds / TICK).round() as usize).flat_map(|_| {
        let inputs = vec![Input::default(); sim.players.len()];
        sim.tick(&inputs, TICK)
    }).collect()
}

fn heard(ev: &[Event]) -> Vec<&str> {
    ev.iter().filter_map(|e| match e {
        Event::Sound { name, .. } if name == START || name == REST => Some(name.as_str()),
        _ => None,
    }).collect()
}

fn man(sim: &mut Sim, at: V3) -> usize {
    let slot = sim.add_player(at).unwrap();
    sim.players[slot].player.pos = at;
    slot
}

/// The man played walks toward -z for `seconds`
fn walk_down(sim: &mut Sim, seconds: f32) {
    let mut input = Input { forward: true, ..Input::default() };
    input.set_look(crate::net::bot::yaw_of([0.0, 0.0, -1.0]), 0.0);
    for _ in 0..(seconds / TICK).round() as usize {
        sim.tick(&[input], TICK);
    }
}

#[test]
fn a_leaf_stays_solid_however_far_it_has_opened() {
    let mut sim = swing();
    press(&mut sim, 0);
    wait(&mut sim, 1.5);
    // Open, the leaf lies along +x from its hinge at z = 0
    sim.players[0].player.pos = [60.0, 0.0, 120.0];
    walk_down(&mut sim, 2.0);
    assert!(sim.players[0].player.pos[2] > 0.0, "he walked through it to {:?}", sim.players[0].player.pos);
}

#[test]
fn a_man_within_the_leafs_footprint_is_touched() {
    let sim = swing();
    assert!(sim.world.leaf_touches_cylinder(0, 0.0, [0.0, 0.0, 50.0], 36.25, 158.0), "shut, on its middle");
    assert!(sim.world.leaf_touches_cylinder(0, 0.0, [30.0, 0.0, 50.0], 36.25, 158.0), "beside it");
    assert!(!sim.world.leaf_touches_cylinder(0, 0.0, [40.0, 0.0, 50.0], 36.25, 158.0));
    // Half open it lies on the diagonal: a man inside the box round it but off the leaf is not touched
    assert!(sim.world.leaf_touches_cylinder(0, 0.5, [35.0, 0.0, 35.0], 36.25, 158.0));
    assert!(!sim.world.leaf_touches_cylinder(0, 0.5, [65.0, 0.0, 5.0], 36.25, 158.0));
}

#[test]
fn a_step_that_sweeps_through_a_man_is_not_taken() {
    let mut sim = swing();
    // The whole turn in one step, past a man clear of the leaf shut and of the leaf open
    sim.doors[0].seconds = TICK;
    man(&mut sim, [64.0, 0.0, 64.0]);
    press(&mut sim, 0);
    wait(&mut sim, TICK * 2.0);
    assert_eq!((sim.door_states[0].open, sim.door_states[0].blocked), (0.0, true));
}

#[test]
fn a_short_clip_is_played_in_its_own_time() {
    let mut sim = swing();
    sim.doors[0].seconds = TICK;
    press(&mut sim, 0);
    wait(&mut sim, TICK);
    assert_eq!(sim.door_states[0].open, 1.0);
}

#[test]
fn a_door_turned_by_hand_waits_afresh() {
    let mut sim = swing();
    man(&mut sim, [60.0, 0.0, 70.0]);
    press(&mut sim, 0);
    wait(&mut sim, 3.0);
    assert!(sim.door_states[0].blocked && sim.door_states[0].wait.is_some());
    sim.door_states[0].busy = 0.0;
    press(&mut sim, 0);
    assert_eq!((sim.door_states[0].blocked, sim.door_states[0].wait), (false, None));
}

#[test]
fn a_pressed_leafs_partner_takes_the_same_way() {
    let mut sim = swing();
    let mut other = sim.doors[0].clone();
    other.center_local = [0.0, 100.0, 150.0];
    let leaf = other.leaf.clone();
    sim.world.add_test_leaf(other.clone(), [-2.0, 0.0, 100.0], [2.0, 200.0, 200.0]);
    sim.world.set_test_leaf_of(1, leaf);
    sim.doors.push(other);
    sim.door_states.push(sim.door_states[0]);
    assert_eq!(sim.linked_leaves(0), [1], "a pair");
    // The partner stands open, the leaf pressed shut: both head open
    sim.door_states[1] = DoorState { open: 1.0, opening: true, ..sim.door_states[1] };
    sim.world.set_door_open(1, 1.0);
    press(&mut sim, 0);
    assert!(sim.door_states[0].opening && sim.door_states[1].opening, "{:?}", sim.door_states);
}

#[test]
fn a_partner_still_busy_going_the_other_way_takes_the_pressed_leafs_way() {
    let mut sim = swing();
    let mut other = sim.doors[0].clone();
    other.center_local = [0.0, 100.0, 150.0];
    let leaf = other.leaf.clone();
    sim.world.add_test_leaf(other.clone(), [-2.0, 0.0, 100.0], [2.0, 200.0, 200.0]);
    sim.world.set_test_leaf_of(1, leaf);
    sim.doors.push(other);
    sim.door_states.push(sim.door_states[0]);
    sim.door_states[1].busy = 1.0;
    press(&mut sim, 0);
    assert!(sim.door_states[0].opening && sim.door_states[1].opening, "{:?}", sim.door_states);
}

/// A later door standing open across the only gap of a wall along x, which is shut aside along the wall's run
pub(crate) fn gap() -> Sim {
    let level = Rc::new(crate::demo::map());
    let (lo, hi) = ([-2.0, 0.0, 0.0], [2.0, 200.0, 100.0]);
    let quarter = std::f32::consts::FRAC_PI_2;
    let walls = [([-3000.0, 0.0, -20.0], [-6.0, 300.0, 20.0]), ([104.0, 0.0, -20.0], [3000.0, 300.0, 20.0])];
    let mut world = CollisionWorld::floor_with_moving_door(0.0, 3000.0, &walls, (lo, hi), Motion::Swing { angle: quarter });
    let (s, c) = (quarter / 2.0).sin_cos();
    let track = Track { places: Vec::new(), turns: vec![(0.0, [0.0, 0.0, 0.0, 1.0]), (1.0, [0.0, s, 0.0, c])], rest_sound: REST.into() };
    world.set_test_leaf_of(0, Arc::new(Leaf { bounds: (lo, hi), track: Some(track), ..Leaf::default() }));
    // (The demo room's own number, so that a way grid has a floor to go by)
    world.set_test_room(1);
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: false };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.doors[0].center_local = [0.0, 100.0, 50.0];
    sim.double_doors = true;
    sim.animated_doors = true;
    sim.god = true;
    sim
}

#[test]
fn a_man_of_the_team_shuts_the_open_leaf_that_fills_his_only_way() {
    let mut sim = gap();
    let (from, beyond) = ([50.0, 0.0, 250.0], [50.0, 0.0, -400.0]);
    sim.add_player(beyond);
    // (The way grid is made with the door as a level starts it: shut)
    let mut squad = squad::Squad::new(Some(crate::net::tactics::Navigation::for_map(&sim, "demo", Some(from))));
    let slot = squad.enlist(&mut sim, 0, &[[50.0, 0.0, 300.0]], 1)[0];
    sim.door_states[0] = crate::door::DoorState { open: 1.0, opening: true, ..sim.door_states[0] };
    sim.world.set_door_open(0, 1.0);
    assert!(!sim.world.door_path_clear([50.0, 0.0, 100.0], [50.0, 0.0, -100.0], 0), "the open leaf fills the gap");
    let mut shut = false;
    let mut last = sim.players[slot].player.pos;
    for _ in 0..(20.0 / TICK) as usize {
        squad.tick(&mut sim, 0, Input::default());
        shut |= sim.door_states[0].open < 0.5;
        let at = sim.players[slot].player.pos;
        // (Walked every step of it: nothing set him down past the leaf)
        assert!((at[0] - last[0]).hypot(at[2] - last[2]) < 30.0, "he jumped from {last:?} to {at:?}");
        last = at;
    }
    assert!(shut && last[2] < -50.0, "he stands at {last:?}, the leaf {} and {}", sim.door_states[0].open, if shut { "was shut" } else { "was never shut" });
}

#[test]
fn a_step_that_carries_a_leaf_right_over_a_man_is_not_taken() {
    let mut sim = swing();
    // A leaf that slides thirty metres along its own line in one step, past a man clear of both ends
    let track = Track { places: vec![(0.0, [0.0; 3]), (1.0, [0.0, 0.0, 3000.0])], turns: Vec::new(), rest_sound: REST.into() };
    let leaf = Arc::new(Leaf { bounds: ([-2.0, 0.0, 0.0], [2.0, 200.0, 100.0]), track: Some(track), ..Leaf::default() });
    sim.world.set_test_leaf_of(0, leaf.clone());
    sim.doors[0].leaf = leaf;
    sim.doors[0].seconds = TICK;
    man(&mut sim, [0.0, 0.0, 190.0]);
    press(&mut sim, 0);
    wait(&mut sim, TICK * 2.0);
    assert_eq!((sim.door_states[0].open, sim.door_states[0].blocked), (0.0, true));
}

#[test]
fn a_man_out_of_a_leafs_reach_is_left_out_of_its_test() {
    let sim = swing();
    let near = |x: f32, z: f32| sim.world.leaf_within_reach(0, [x, 0.0, z], 36.25);
    assert!(near(0.0, 50.0) && near(130.0, 0.0) && near(0.0, -30.0), "what the leaf can touch");
    assert!(!near(600.0, 0.0) && !near(0.0, -600.0) && !near(500.0, 500.0));
}

#[test]
fn it_sounds_as_it_starts_and_as_it_comes_to_rest() {
    let mut sim = swing();
    let ev = press(&mut sim, 0);
    assert_eq!(heard(&ev), [START]);
    assert_eq!(heard(&wait(&mut sim, 1.5)), [REST]);
    assert_eq!(sim.door_states[0].open, 1.0);
    let ev = press(&mut sim, 0);
    assert_eq!(heard(&ev), [START], "the start sound either way");
    assert_eq!(heard(&wait(&mut sim, 1.5)), [REST]);
    assert_eq!(sim.door_states[0].open, 0.0);
}

#[test]
fn a_press_in_motion_turns_it_round_where_it_is_with_no_new_start() {
    let mut sim = swing();
    press(&mut sim, 0);
    wait(&mut sim, 0.6);
    let at = sim.door_states[0].open;
    sim.door_states[0].busy = 0.0;
    let ev = press(&mut sim, 0);
    assert_eq!(heard(&ev), Vec::<&str>::new());
    let ev = wait(&mut sim, at - 0.1);
    assert!(sim.door_states[0].open > 0.0, "it goes back over only the part done");
    assert_eq!(heard(&ev), Vec::<&str>::new());
    assert_eq!(heard(&wait(&mut sim, 0.3)), [REST]);
    assert_eq!(sim.door_states[0].open, 0.0);
}

#[test]
fn a_man_in_its_way_holds_it_and_after_more_than_five_seconds_it_turns_round() {
    let mut sim = swing();
    man(&mut sim, [60.0, 0.0, 70.0]);
    press(&mut sim, 0);
    wait(&mut sim, 1.0);
    let held = sim.door_states[0];
    assert!(held.open > 0.0 && held.open < 0.6 && held.opening && held.blocked, "{held:?}");
    let ev = wait(&mut sim, 3.9);
    assert!(sim.door_states[0].open == held.open && sim.door_states[0].opening, "not yet five seconds: {:?}", sim.door_states[0]);
    assert_eq!(heard(&ev), Vec::<&str>::new());
    let ev = wait(&mut sim, 1.0);
    assert!(!sim.door_states[0].opening, "{:?}", sim.door_states[0]);
    assert_eq!(heard(&ev), [REST], "it came back over the part done");
    assert_eq!(sim.door_states[0].open, 0.0);
}

#[test]
fn it_goes_on_as_soon_as_the_man_is_gone() {
    let mut sim = swing();
    let slot = man(&mut sim, [60.0, 0.0, 70.0]);
    press(&mut sim, 0);
    wait(&mut sim, 1.0);
    let held = sim.door_states[0].open;
    sim.players[slot].player.pos = [900.0, 0.0, 900.0];
    wait(&mut sim, TICK * 2.0);
    assert!(sim.door_states[0].open > held && !sim.door_states[0].blocked && sim.door_states[0].wait.is_none(), "{:?}", sim.door_states[0]);
}

#[test]
fn an_ai_man_in_its_way_walks_back_off_it_and_it_opens() {
    let mut sim = swing();
    let slot = man(&mut sim, [60.0, 0.0, 70.0]);
    sim.players[slot].ai_played = true;
    press(&mut sim, 0);
    wait(&mut sim, 3.0);
    assert_eq!(sim.door_states[0].open, 1.0, "he stands at {:?}", sim.players[slot].player.pos);
}

// The stock leaves whose own doorway is not known take the room beyond them
#[test]
fn a_leaf_with_one_room_takes_the_room_on_its_other_side() {
    let maps = crate::rse::map4::tests::later_files("map");
    let (mut one, mut widened) = (0, 0);
    for map in &maps {
        let install = map.ancestors().find(|a| a.join("Mods").is_dir()).expect("in an install");
        let Ok(level) = crate::rse::level::LaterLevel::open(install, map.strip_prefix(install).unwrap()) else { continue };
        let level: Rc<dyn crate::level::Level> = Rc::new(level);
        let listed = level.doors();
        if listed.iter().all(|d| d.rooms.len() != 1) {
            continue;
        }
        let world = CollisionWorld::from_level(level.as_ref(), crate::collision::Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let sim = Sim::new(level.clone(), world, config, None, Vec::new());
        for (before, after) in listed.iter().zip(&sim.doors).filter(|(d, _)| d.rooms.len() == 1) {
            one += 1;
            widened += usize::from(after.rooms.len() > 1);
            assert_eq!(after.rooms[0], before.rooms[0]);
        }
    }
    if !maps.is_empty() {
        eprintln!("DOORS with one room {one}, of which {widened} take the other side");
        assert!(widened > 0 && widened <= one);
    }
}

// Stock doorways where the open leaves leave less room than a man's width: straight ways through the doorway, clear
// of the walls, of which none is clear of the leaves as they stand open
pub(super) struct Narrowed {
    pub(super) level: Rc<dyn crate::level::Level>,
    pub(super) name: String,
    pub(super) door: usize,
    pub(super) middle: V3,
    pub(super) normal: V3,
    /// How far along the leaf from its middle a way is clear of the walls, nearest the middle first
    pub(super) across: f32,
}

pub(super) fn narrowed_doorways() -> (usize, [usize; 2], Vec<Narrowed>) {
    let maps = crate::rse::map4::tests::later_files("map");
    let (mut doorways, mut narrowed) = ([0, 0], Vec::new());
    for map in &maps {
        let install = map.ancestors().find(|a| a.join("Mods").is_dir()).expect("in an install");
        let Ok(level) = crate::rse::level::LaterLevel::open(install, map.strip_prefix(install).unwrap()) else { continue };
        let level: Rc<dyn crate::level::Level> = Rc::new(level);
        if level.doors().is_empty() {
            continue;
        }
        let mut sim = sim_of(&level);
        for i in 0..sim.doors.len() {
            sim.world.set_door_open(i, 1.0);
        }
        for i in 0..sim.doors.len() {
            if sim.linked_leaves(i).iter().any(|&k| k < i) {
                continue;
            }
            // Twice: where the leaf stands shut (its doorway) and where it stands open (what it swings out across).
            // A way square to the leaf there, from its hinge out to its middle
            for stands in [0.0f32, 1.0] {
            let (middle, hinge) = (sim.doors[i].center(stands), sim.doors[i].place([0.0; 3], stands));
            let (x, z) = (middle[0] - hinge[0], middle[2] - hinge[2]);
            let long = x.hypot(z);
            let n = if long > 1.0 { [-z / long, 0.0, x / long] } else { sim.doors[i].normal() };
            let tangent = [n[2], 0.0, -n[0]];
            let (mut walls_let, mut leaves_let) = (None, false);
            let mut offsets: Vec<f32> = (-50..=50).map(|s| s as f32 * 4.0).collect();
            offsets.sort_by(|a, b| a.abs().total_cmp(&b.abs()));
            for across in offsets {
                let at = |d: f32| [0, 1, 2].map(|k| middle[k] + tangent[k] * across + n[k] * d);
                let way: Option<Vec<V3>> = (-10..=10).map(|s| {
                    let p = at(s as f32 * 10.0);
                    let feet = [p[0], sim.world.ground_at(p[0], p[2], p[1])?, p[2]];
                    let rooms = sim.visibility.rooms_holding(&sim.level, [feet[0], feet[1] + 50.0, feet[2]], None);
                    rooms.iter().all(|&r| sim.world.structural_clearance_in(&Player::new(feet), r) >= -0.5).then_some(feet)
                }).collect();
                let Some(way) = way else { continue };
                walls_let.get_or_insert(across);
                if way.windows(2).all(|w| (0..sim.doors.len()).all(|k| sim.world.door_path_clear(w[0], w[1], k))) {
                    leaves_let = true;
                    break;
                }
            }
            doorways[stands as usize] += usize::from(walls_let.is_some());
            if let Some(across) = walls_let && !leaves_let {
                let name = format!("{} {}", map.file_stem().unwrap().to_string_lossy(), sim.doors[i].name);
                narrowed.push(Narrowed { level: level.clone(), name: format!("{name} at {stands}"), door: i, middle, normal: n, across });
            }
            }
        }
    }
    (maps.len(), doorways, narrowed)
}

pub(super) fn sim_of(level: &Rc<dyn crate::level::Level>) -> Sim {
    let world = CollisionWorld::from_level(level.as_ref(), crate::collision::Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level.clone(), world, config, None, Vec::new());
    (sim.double_doors, sim.door_sounds, sim.animated_doors) = (true, true, true);
    sim.god = true;
    sim
}

#[test]
#[ignore = "a count over the installs"]
fn the_stock_doorways_an_open_leaf_narrows_are_counted() {
    let (maps, doorways, narrowed) = narrowed_doorways();
    for d in &narrowed {
        eprintln!("DOORS narrowed {} across {} at {:.0?} normal {:.2?}", d.name, d.across, d.middle, d.normal);
    }
    eprintln!("DOORS ways through where the leaf stands shut and open {doorways:?}, of which the open leaves leave less than a man's width {}, maps {maps}", narrowed.len());
}

#[test]
fn a_man_the_leaf_cannot_come_to_is_not_collected_for_its_swing() {
    let mut sim = swing();
    man(&mut sim, [0.0, 0.0, 600.0]);
    // (The scene's own player stands by the leaf)
    assert_eq!((sim.solid_bodies(Some(0)).len(), sim.solid_bodies(None).len()), (1, 2));
}

#[test]
fn an_ai_man_who_shuts_one_of_a_pair_takes_its_partner_along() {
    let mut sim = swing();
    let mut other = sim.doors[0].clone();
    other.center_local = [0.0, 100.0, 150.0];
    let leaf = other.leaf.clone();
    sim.world.add_test_leaf(other.clone(), [-2.0, 0.0, 100.0], [2.0, 200.0, 200.0]);
    sim.world.set_test_leaf_of(1, leaf);
    sim.doors.push(other);
    sim.door_states.push(sim.door_states[0]);
    for k in 0..2 {
        sim.door_states[k] = crate::door::DoorState { open: 1.0, opening: true, ..sim.door_states[k] };
        sim.world.set_door_open(k, 1.0);
    }
    sim.shut_leaf(0, crate::sim::doornote::DoorBy::Npc(0), crate::sim::SoundBy::Npc(0));
    assert!(!sim.door_states[0].opening && !sim.door_states[1].opening, "{:?}", sim.door_states);
}

// The player stands where the leaf swings: it comes back, and the man does not shut it over and over
#[test]
fn a_man_of_the_team_does_not_shut_a_leaf_again_and_again_on_the_player() {
    let mut sim = gap();
    let (from, beyond) = ([50.0, 0.0, -250.0], [50.0, 0.0, 400.0]);
    sim.add_player(beyond);
    let mut squad = squad::Squad::new(Some(crate::net::tactics::Navigation::for_map(&sim, "demo", Some(from))));
    let slot = squad.enlist(&mut sim, 0, &[[50.0, 0.0, -300.0]], 1)[0];
    // Another man at the keys stands still where the leaf comes down
    man(&mut sim, [45.0, 0.0, 50.0]);
    sim.door_states[0] = crate::door::DoorState { open: 1.0, opening: true, ..sim.door_states[0] };
    sim.world.set_door_open(0, 1.0);
    let (mut shut, mut was) = (0, true);
    for _ in 0..(30.0 / TICK) as usize {
        squad.tick(&mut sim, 0, Input::default());
        let opening = sim.door_states[0].opening;
        shut += u32::from(was && !opening && !sim.door_states[0].blocked);
        was = opening;
    }
    assert!((1..=3).contains(&shut), "shut {shut} times in 30 s, the man at {:?}", sim.players[slot].player.pos);
}

// Opened or shut, he has had his say: for a while the leaf is not his to shut again
#[test]
fn a_man_leaves_a_leaf_he_has_had_a_hand_in_be_for_a_while() {
    use crate::sim::doornote::DoorBy;
    let mut sim = swing();
    let open = |sim: &mut Sim| {
        sim.door_states[0] = crate::door::DoorState { open: 1.0, opening: true, busy: 0.0, ..sim.door_states[0] };
        sim.world.set_door_open(0, 1.0);
    };
    let shut = |sim: &mut Sim, man: usize| {
        sim.shut_leaf(0, DoorBy::Npc(man), crate::sim::SoundBy::Npc(man));
        !sim.door_states[0].opening
    };
    open(&mut sim);
    assert!(shut(&mut sim, 0));
    open(&mut sim);
    assert!(!shut(&mut sim, 0), "he has just shut it");
    assert!(shut(&mut sim, 1), "another may");
    // One who opened it
    sim.door_states[0] = crate::door::DoorState { open: 0.0, opening: false, busy: 0.0, ..sim.door_states[0] };
    assert!(!sim.ai_open(0, Some(DoorBy::Npc(2))).is_empty());
    open(&mut sim);
    assert!(!shut(&mut sim, 2), "he has just opened it");
    sim.time += 60.0;
    assert!(shut(&mut sim, 0) && { open(&mut sim); shut(&mut sim, 2) }, "after a while");
}
