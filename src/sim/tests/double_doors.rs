//! One use works both leaves of a double door, and a man in the way of a swinging leaf holds it

use std::rc::Rc;
use std::sync::Arc;

use super::*;
use crate::collision::Params;
use crate::door::{Leaf, Motion};

const QUARTER: f32 = std::f32::consts::FRAC_PI_2;

/// Two swinging leaves that stand shut across x = 0 and meet at z = 100: leaf 0 hinged at z = 0, leaf 1 at
/// z = 200, both opening toward +x in a second. The man played stands before them at -x
pub(super) fn pair(rule: bool) -> Sim {
    pair_with(rule, &[])
}

/// `pair` with the boxes `walls` standing on its floor
fn pair_with(rule: bool, walls: &[(V3, V3)]) -> Sim {
    let level = Rc::new(crate::demo::map());
    let (lo, hi) = ([-2.0, 0.0, 0.0], [2.0, 200.0, 100.0]);
    let mut world = CollisionWorld::floor_with_moving_door(0.0, 3000.0, walls, (lo, hi), Motion::Swing { angle: QUARTER });
    let mut other = world.doors().next().unwrap().clone();
    other.name = "101_b".into();
    other.origin = [0.0, 0.0, 200.0];
    other.axes = [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]];
    other.motion = Motion::Swing { angle: -QUARTER };
    world.add_test_leaf(other, [-2.0, 0.0, 100.0], [2.0, 200.0, 200.0]);
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.doors[0].name = "101_a".into();
    for d in &mut sim.doors {
        d.center_local = [0.0, 100.0, 50.0];
        d.leaf = Arc::new(Leaf { bounds: (lo, hi), ..Leaf::default() });
        d.open_sound = "C_DROPEN.WAV".into();
        d.close_sound = "C_DRSHUT.WAV".into();
    }
    sim.add_player([-120.0, 0.0, 100.0]);
    sim.double_doors = rule;
    sim.animated_doors = true;
    sim.door_sounds = true;
    sim.god = true;
    sim
}

/// The man in `slot` presses use looking at leaf `door`
fn press(sim: &mut Sim, slot: usize, door: usize) -> Vec<Event> {
    let (eye, at) = (sim.eye(slot), sim.doors[door].center(sim.door_states[door].open));
    let d = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let mut ev = Vec::new();
    sim.use_door(slot, [d[0] / len, d[1] / len, -d[2] / len], &mut ev);
    ev
}

fn wait(sim: &mut Sim, seconds: f32) {
    for _ in 0..(seconds / TICK).round() as usize {
        let inputs = vec![Input::default(); sim.players.len()];
        sim.tick(&inputs, TICK);
    }
}

fn opening(sim: &Sim) -> [bool; 2] {
    [sim.door_states[0].opening, sim.door_states[1].opening]
}

fn open(sim: &Sim) -> [f32; 2] {
    [sim.door_states[0].open, sim.door_states[1].open]
}

fn sounds(ev: &[Event]) -> usize {
    ev.iter().filter(|e| matches!(e, Event::Sound { .. })).count()
}

/// A man who only stands: a player slot a player plays
fn man(sim: &mut Sim, at: V3) -> usize {
    let slot = sim.add_player(at).unwrap();
    sim.players[slot].player.pos = at;
    slot
}

#[test]
fn one_use_works_both_leaves_each_with_its_own_sound() {
    let mut sim = pair(true);
    let ev = press(&mut sim, 0, 0);
    assert_eq!((opening(&sim), sounds(&ev)), ([true, true], 2), "{ev:?}");
    wait(&mut sim, 1.1);
    assert_eq!(open(&sim), [1.0, 1.0]);
    let ev = press(&mut sim, 0, 0);
    assert_eq!((opening(&sim), sounds(&ev)), ([false, false], 2), "{ev:?}");
}

#[test]
fn an_older_file_turns_only_the_leaf_used() {
    let mut sim = pair(false);
    let ev = press(&mut sim, 0, 0);
    assert_eq!((opening(&sim), sounds(&ev)), ([true, false], 1), "{ev:?}");
}

#[test]
fn leaves_are_linked_by_their_boxes_in_one_room_whatever_their_portals() {
    let mut sim = pair(true);
    assert_eq!((sim.linked_leaves(0), sim.linked_leaves(1)), (vec![1], vec![0]));
    sim.doors[1].name = "102_b".into();
    assert!(sim.linked_leaves(0).is_empty(), "another room's");
    sim.doors[1].name = "101_b".into();
    // Grown by 5 on every side, two boxes reach each other over 10 and not over more
    sim.doors[1].origin[2] = 209.9;
    assert_eq!(sim.linked_leaves(0), vec![1]);
    sim.doors[1].origin[2] = 210.1;
    assert!(sim.linked_leaves(0).is_empty());
    // The older rule asks only for the portal
    sim.double_doors = false;
    for d in &mut sim.doors {
        d.portal = Some(0);
    }
    assert_eq!(sim.linked_leaves(0), vec![1]);
}

#[test]
fn a_locked_or_jammed_leaf_is_left_out_and_does_not_stop_the_other() {
    let mut sim = pair(true);
    sim.locked_doors = true;
    sim.gadgets.locked.push(1);
    let ev = press(&mut sim, 0, 0);
    assert_eq!((opening(&sim), sounds(&ev)), ([true, false], 1), "{ev:?}");
    let mut sim = pair(true);
    sim.locked_doors = true;
    sim.gadgets.jammed.push(1);
    press(&mut sim, 0, 0);
    assert_eq!(opening(&sim), [true, false]);
}

#[test]
fn a_second_press_inside_a_second_does_nothing_and_leaves_out_of_step_change_places() {
    let mut sim = pair(true);
    press(&mut sim, 0, 0);
    wait(&mut sim, 0.9);
    let ev = press(&mut sim, 0, 0);
    assert_eq!((opening(&sim), sounds(&ev)), ([true, true], 0), "{ev:?}");
    wait(&mut sim, 0.2);
    press(&mut sim, 0, 0);
    assert_eq!(opening(&sim), [false, false]);
    // One open and one shut: each turns its own way
    let mut sim = pair(true);
    sim.door_states[1] = DoorState { open: 1.0, opening: true, ..DoorState::default() };
    sim.world.set_door_open(1, 1.0);
    press(&mut sim, 0, 0);
    assert_eq!(opening(&sim), [true, false]);
}

#[test]
fn an_automatic_leaf_is_never_busy() {
    let mut sim = pair(true);
    sim.doors[1].auto = true;
    press(&mut sim, 0, 0);
    assert_eq!((sim.door_states[0].busy > 0.0, sim.door_states[1].busy), (true, 0.0));
}

#[test]
fn a_man_ahead_holds_a_leaf_at_the_start_and_the_other_goes_on() {
    let mut sim = pair(true);
    let slot = man(&mut sim, [32.0, 0.0, 50.0]);
    press(&mut sim, 0, 0);
    wait(&mut sim, 1.2);
    assert_eq!(open(&sim), [0.0, 1.0]);
    assert!(sim.door_states[0].blocked && sim.holds_leaf(0, slot));
    // Gone, the leaf waits 0.4 of a second and goes on
    sim.players[slot].player.pos = [600.0, 0.0, 600.0];
    wait(&mut sim, 0.35);
    assert_eq!(open(&sim)[0], 0.0);
    wait(&mut sim, 0.1);
    assert!(open(&sim)[0] > 0.0, "{:?}", sim.door_states[0]);
}

#[test]
fn an_older_file_swings_the_leaf_through_the_man() {
    let mut sim = pair(false);
    man(&mut sim, [32.0, 0.0, 50.0]);
    press(&mut sim, 0, 0);
    wait(&mut sim, 1.1);
    assert_eq!(open(&sim)[0], 1.0);
}

#[test]
fn a_man_behind_the_way_a_leaf_moves_does_not_hold_it() {
    let mut sim = pair(true);
    man(&mut sim, [-32.0, 0.0, 50.0]);
    press(&mut sim, 0, 0);
    wait(&mut sim, 1.1);
    assert_eq!(open(&sim), [1.0, 1.0]);
}

#[test]
fn a_shutting_leaf_waits_in_its_last_30_degrees_for_a_man_in_the_doorway() {
    let mut sim = pair(true);
    press(&mut sim, 0, 0);
    wait(&mut sim, 1.2);
    let slot = man(&mut sim, [-30.0, 0.0, 50.0]);
    press(&mut sim, 0, 0);
    wait(&mut sim, 1.5);
    let [a, b] = open(&sim);
    assert!(a > 0.0 && a < 1.0 / 3.0 && b == 0.0, "{a} {b}");
    assert!(sim.holds_leaf(0, slot));
}

#[test]
fn past_30_degrees_a_leaf_goes_through_a_man() {
    let mut sim = pair(true);
    man(&mut sim, [58.0, 0.0, 15.5]);
    press(&mut sim, 0, 0);
    wait(&mut sim, 1.1);
    assert_eq!(open(&sim), [1.0, 1.0]);
}

#[test]
fn an_ai_man_who_wants_a_shut_leaf_open_presses_it_once() {
    let mut sim = pair(true);
    assert_eq!(sim.ai_open(0, None), vec![(1, true), (0, true)]);
    // On its way, or open, it is not pressed again
    wait(&mut sim, 0.5);
    assert!(sim.ai_open(0, None).is_empty() && sim.ai_open(1, None).is_empty());
    wait(&mut sim, 1.0);
    assert!(sim.ai_open(0, None).is_empty());
    assert_eq!(opening(&sim), [true, true]);
    // The older rule opens the one leaf it names
    let mut sim = pair(false);
    assert_eq!(sim.ai_open(0, None), vec![(0, true)]);
    assert_eq!(opening(&sim), [true, false]);
}

#[test]
fn an_ai_man_goes_by_an_open_leaf_of_a_pair_unless_the_shut_one_is_in_his_way() {
    let mut sim = pair(true);
    let both = [0, 1];
    assert_eq!(sim.leaves_wanted(&both, [-60.0, 0.0, 50.0], [60.0, 0.0, 50.0]), vec![0, 1]);
    sim.door_states[1] = DoorState { open: 1.0, opening: true, ..DoorState::default() };
    sim.world.set_door_open(1, 1.0);
    // Through leaf 0's half he opens it; clear of it he walks on
    assert_eq!(sim.leaves_wanted(&both, [-60.0, 0.0, 50.0], [60.0, 0.0, 50.0]), vec![0]);
    assert!(sim.leaves_wanted(&both, [-60.0, 0.0, 160.0], [-40.0, 0.0, 160.0]).is_empty());
}

#[test]
fn an_ai_man_walks_back_off_a_leaf_he_holds_and_it_goes_on() {
    let mut sim = pair(true);
    sim.npcs.push(crate::sim::characters::Npc { pos: [32.0, 0.0, 50.0], floor: 0.0, ..Default::default() });
    press(&mut sim, 0, 0);
    wait(&mut sim, 0.2);
    assert_eq!(open(&sim)[0], 0.0);
    for _ in 0..(3.0 / TICK) as usize {
        sim.back_off(0, 0, false, TICK);
        wait(&mut sim, TICK);
    }
    assert!(sim.npcs[0].pos[0] > 38.0, "{:?}", sim.npcs[0].pos);
    assert_eq!(open(&sim)[0], 1.0);
}

/// How far the character who only just touches the leaf, holding it, goes back in one tick
fn step_back(npc: crate::sim::characters::Npc, hurry: bool) -> f32 {
    let mut sim = pair(true);
    sim.npcs.push(npc);
    press(&mut sim, 0, 0);
    wait(&mut sim, 0.2);
    // (put back where he only just touches it)
    sim.npcs[0].pos = [38.2, 0.0, 50.0];
    assert!(sim.back_off(0, 0, hurry, TICK));
    (sim.npcs[0].pos[0] - 38.2).hypot(sim.npcs[0].pos[2] - 50.0)
}

#[test]
fn a_man_goes_back_off_a_leaf_at_the_pace_he_has() {
    use crate::sim::characters::{Gait, Npc};
    let man = || Npc { pos: [38.2, 0.0, 50.0], floor: 0.0, ..Default::default() };
    let terrorist = |gait| Npc { mind: Some(crate::sim::terrorist::tests::going(gait)), ..man() };
    let near = |got: f32, speed: f32| assert!((got - speed * TICK).abs() < 0.1, "{got} at {speed}");
    near(step_back(terrorist(Gait::Run), false), crate::sim::terrorist::RUN_SPEED);
    near(step_back(terrorist(Gait::Walk), false), crate::sim::terrorist::WALK_SPEED);
    near(step_back(terrorist(Gait::Creep), false), crate::sim::terrorist::CREEP_SPEED);
    // A hostage, hurried or not
    near(step_back(man(), true), crate::sim::terrorist::RUN_SPEED);
    near(step_back(man(), false), crate::sim::terrorist::WALK_SPEED);
}

// With the legs' table he backs off it with the legs and at the speed of a man who walks back, limping if a leg is hurt
#[test]
fn a_terrorist_backs_off_a_leaf_with_the_legs_of_a_man_who_walks_back() {
    use crate::sim::characters::{Gait, Npc};
    use crate::sim::terrorist::{LEG_MOTIONS, LegPace, MOTION_FRAME_TIME};
    let table = LegPace::from_travel(|name| LEG_MOTIONS.iter().position(|&m| m == name).map(|i| (50.0 + 10.0 * i as f32) * MOTION_FRAME_TIME)).unwrap();
    for (leg_wounds, motion) in [(0, "rmu_bk1"), (1, "rmu_wbk2")] {
        let mut sim = pair(true);
        (sim.terrorist_pace, sim.terrorist_legs, sim.leg_pace) = (true, true, Some(table));
        sim.pace = crate::sim::terrorist::WalkPace::from_travel(1.0, 2.0, 1.5);
        let health = crate::combat::Health { leg_wounds, ..Default::default() };
        sim.npcs.push(Npc { pos: [38.2, 0.0, 50.0], floor: 0.0, terrorist: true, class: crate::equipment::MotionClass::Terrorist, health, mind: Some(crate::sim::terrorist::tests::going(Gait::Walk)), ..Default::default() });
        press(&mut sim, 0, 0);
        wait(&mut sim, 0.2);
        sim.npcs[0].pos = [38.2, 0.0, 50.0];
        assert!(sim.back_off(0, 0, false, TICK));
        let went = (sim.npcs[0].pos[0] - 38.2).hypot(sim.npcs[0].pos[2] - 50.0);
        assert!((went - table.speed(motion).unwrap() * TICK).abs() < 0.1, "{motion}: {went}");
        assert_eq!(sim.npcs[0].legs, Some(motion));
    }
}

/// Leaf 1 standing open beside the shut leaf 0
fn half_open() -> Sim {
    let mut sim = pair(true);
    sim.door_states[1] = DoorState { open: 1.0, opening: true, ..DoorState::default() };
    sim.world.set_door_open(1, 1.0);
    sim
}

// A press would turn the open leaf shut, and the man who then met it would turn both again, for ever
#[test]
fn an_ai_man_who_opens_the_shut_leaf_of_a_half_open_pair_leaves_the_other_open() {
    let mut sim = half_open();
    assert_eq!(sim.ai_open(0, None), vec![(0, true)]);
    assert_eq!(opening(&sim), [true, true]);
}

#[test]
fn a_teams_opening_opens_the_shut_leaf_of_a_half_open_pair() {
    let mut sim = half_open();
    sim.team_open(0, 0);
    assert_eq!(opening(&sim), [true, true]);
}

#[test]
fn a_man_a_wall_keeps_on_the_leaf_is_not_said_to_go_back() {
    let mut sim = pair_with(true, &[([69.0, 0.0, -100.0], [80.0, 200.0, 200.0])]);
    sim.npcs.push(crate::sim::characters::Npc { pos: [32.0, 0.0, 50.0], floor: 0.0, ..Default::default() });
    press(&mut sim, 0, 0);
    wait(&mut sim, 0.2);
    for _ in 0..(1.0 / TICK) as usize {
        sim.back_off(0, 0, false, TICK);
        wait(&mut sim, TICK);
    }
    assert!(sim.leaf_held_by(0, sim.npcs[0].pos), "{:?}", sim.npcs[0].pos);
    assert!(!sim.back_off(0, 0, false, TICK), "{:?}", sim.npcs[0].pos);
}

// Standing 100 over the floor behind him, the man would fall off what he stands on
#[test]
fn a_man_does_not_back_off_a_leaf_over_a_drop() {
    let mut sim = pair(true);
    sim.npcs.push(crate::sim::characters::Npc { pos: [32.0, 100.0, 50.0], floor: 100.0, ..Default::default() });
    press(&mut sim, 0, 0);
    wait(&mut sim, 0.2);
    assert!(sim.leaf_held_by(0, sim.npcs[0].pos));
    assert!(!sim.back_off(0, 0, false, TICK));
    assert_eq!((sim.npcs[0].pos, sim.npcs[0].floor), ([32.0, 100.0, 50.0], 100.0));
}

// The kick takes the lock off a leaf still inside its second; only its swing waits
#[test]
fn a_lock_shot_off_inside_a_leafs_second_stays_off() {
    let mut sim = pair(true);
    press(&mut sim, 0, 0);
    wait(&mut sim, 1.1);
    press(&mut sim, 0, 0);
    wait(&mut sim, 0.2);
    sim.locked_doors = true;
    sim.gadgets.locked.extend([0, 1]);
    let mut ev = Vec::new();
    sim.shoot_door(0, 100_000, Shooter::Player(0), [0.0, 100.0, 50.0], &mut ev);
    assert!(sim.gadgets.locked.is_empty(), "{:?}", sim.gadgets.locked);
    assert_eq!(opening(&sim), [false, false]);
}

// A man who holds a turning leaf and is not the one opening it walks back off it too, without turning to it
#[test]
fn a_character_who_stands_in_a_leafs_way_walks_back_off_it_without_turning() {
    let mut sim = pair(true);
    sim.npcs.push(crate::sim::characters::Npc { pos: [32.0, 0.0, 50.0], floor: 0.0, yaw: 33.0, ..Default::default() });
    press(&mut sim, 0, 0);
    wait(&mut sim, 3.0);
    assert!(sim.npcs[0].pos[0] > 38.0, "{:?}", sim.npcs[0].pos);
    assert_eq!((open(&sim), sim.npcs[0].yaw, sim.npcs[0].walking), ([1.0, 1.0], 33.0, false));
}

#[test]
fn a_character_with_a_wall_at_his_back_stays_and_holds_the_leaf() {
    let mut sim = pair_with(true, &[([69.0, 0.0, -100.0], [80.0, 200.0, 200.0])]);
    sim.npcs.push(crate::sim::characters::Npc { pos: [32.0, 0.0, 50.0], floor: 0.0, ..Default::default() });
    press(&mut sim, 0, 0);
    wait(&mut sim, 3.0);
    assert!(open(&sim)[0] < 1.0 && sim.leaf_held_by(0, sim.npcs[0].pos), "{:?} {:?}", open(&sim), sim.npcs[0].pos);
}

#[test]
fn an_ai_operative_who_stands_in_a_leafs_way_walks_back_off_it_without_turning() {
    let mut sim = pair(true);
    let slot = man(&mut sim, [32.0, 0.0, 50.0]);
    sim.players[slot].ai_played = true;
    press(&mut sim, 0, 0);
    wait(&mut sim, 3.0);
    let p = &sim.players[slot];
    assert!(p.player.pos[0] > 38.0, "{:?}", p.player.pos);
    assert_eq!((open(&sim), p.look), ([1.0, 1.0], (0, 0)));
}

// Before the rule a man stepped back off nothing; the player's man is never moved
#[test]
fn the_players_man_in_a_leafs_way_is_not_moved() {
    let mut sim = pair(true);
    let slot = man(&mut sim, [32.0, 0.0, 50.0]);
    press(&mut sim, 0, 0);
    wait(&mut sim, 3.0);
    assert_eq!((sim.players[slot].player.pos, open(&sim)[0] < 1.0), ([32.0, 0.0, 50.0], true));
}

/// Prints every pair of doors of every level on which the two ways of linking leaves differ (run with
/// `--nocapture`), and holds that each leaf the portal rule gave a partner still has one or is listed
#[test]
fn the_two_ways_of_linking_leaves_over_every_level() {
    let Ok(levels) = std::fs::read_dir("data/map") else {
        eprintln!("SKIPPED: no game data");
        return;
    };
    let mut files: Vec<_> = levels.flatten().filter_map(|d| std::fs::read_dir(d.path()).ok()).flat_map(|d| d.flatten().map(|f| f.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("map"))).collect();
    files.sort();
    let (mut maps, mut doors, mut same, mut only_old, mut only_new, mut unnumbered, mut most) = (0, 0, 0, 0, 0, 0, 1);
    for file in files {
        let Ok(map) = crate::map::read(&file) else { continue };
        let all = crate::door::doors(&map);
        let states = vec![DoorState::default(); all.len()];
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        maps += 1;
        for i in 0..all.len() {
            let object = |k: usize| all[k].anim.is_some_and(|a| a.object);
            if object(i) {
                continue;
            }
            doors += 1;
            unnumbered += usize::from(crate::map::object_room(&all[i].name).is_none());
            let new = crate::sim::door_use::linked(&all, &states, i);
            // Linked leaves stand by each other
            let reach = |k: usize| {
                let (lo, hi) = all[k].leaf.bounds;
                0.5 * (0..3).map(|a| (hi[a] - lo[a]).powi(2)).sum::<f32>().sqrt()
            };
            for &k in &new {
                let (a, b) = (all[i].center(0.0), all[k].center(0.0));
                let apart = (0..3).map(|n| (a[n] - b[n]).powi(2)).sum::<f32>().sqrt();
                assert!(apart <= 2.0 * (reach(i) + reach(k)), "{name}: {} and {} stand {apart} apart", all[i].name, all[k].name);
            }
            most = most.max(new.len() + 1);
            for k in i + 1..all.len() {
                let old = all[i].portal.is_some() && all[i].portal == all[k].portal && !object(k);
                match (old, new.contains(&k)) {
                    (true, true) => same += 1,
                    (true, false) => {
                        only_old += 1;
                        println!("LINK {name}: portal only: {} + {}", all[i].name, all[k].name);
                    }
                    (false, true) => {
                        only_new += 1;
                        println!("LINK {name}: boxes only: {} + {}", all[i].name, all[k].name);
                    }
                    (false, false) => {}
                }
            }
        }
    }
    println!("LINK totals: {maps} maps, {doors} doors, {same} pairs by both, {only_old} by portal only, {only_new} by boxes only, {unnumbered} doors with no room number, largest group {most}");
    assert!(maps > 0 && same + only_new > 0);
    assert_eq!(only_old, 0, "leaves the portal rule paired have lost their partner");
}
