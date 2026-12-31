//! The hand on a door (`Input::door`, the setting `fluid_doors`)

use super::double_doors_tests::pair;
use super::door_hand::{DOOR_NOTCH, DOOR_STEPS, DoorHandAt};
use super::*;

/// The middle of the pair's leaf 0 standing shut
const LEAF: V3 = [0.0, 100.0, 50.0];

/// The man before the pair, near enough to work it, looking at leaf 0, with doors free to stop anywhere
fn hand_room() -> Sim {
    let mut sim = pair(true);
    sim.players[0].player = Player::new([-70.0, 0.0, 100.0]);
    sim.free_doors = true;
    sim.tick(&[looking(&sim, 0)], TICK);
    sim
}

fn looking(sim: &Sim, door: i8) -> Input {
    let eye = sim.eye(0);
    let d = unit3([LEAF[0] - eye[0], LEAF[1] - eye[1], LEAF[2] - eye[2]]);
    Input { yaw: quantize((-d[0]).atan2(d[2]).to_degrees()), pitch: quantize(d[1].asin().to_degrees()), door, ..Input::default() }
}

/// One tick with the hand moving by `steps`
fn hand(sim: &mut Sim, steps: i8) -> Vec<Event> {
    let input = looking(sim, steps);
    sim.tick(&[input], TICK)
}

fn wait(sim: &mut Sim, seconds: f32) -> Vec<Event> {
    (0..(seconds / TICK).round() as usize).flat_map(|_| hand(sim, 0)).collect()
}

fn open(sim: &Sim) -> [f32; 2] {
    [sim.door_states[0].open, sim.door_states[1].open]
}

fn sounds(ev: &[Event]) -> usize {
    ev.iter().filter(|e| matches!(e, Event::Sound { .. })).count()
}

#[test]
fn a_notch_is_a_tenth_of_the_way() {
    assert_eq!(f32::from(DOOR_NOTCH) / DOOR_STEPS as f32, 0.1);
}

#[test]
fn notches_open_both_leaves_by_tenths_and_shut_them_again() {
    let mut sim = hand_room();
    hand(&mut sim, DOOR_NOTCH);
    wait(&mut sim, 1.5);
    assert_eq!(open(&sim), [0.1, 0.1]);
    for _ in 0..4 {
        hand(&mut sim, DOOR_NOTCH);
    }
    wait(&mut sim, 1.5);
    assert_eq!(open(&sim), [0.5, 0.5]);
    hand(&mut sim, -5 * DOOR_NOTCH);
    wait(&mut sim, 1.5);
    assert_eq!(open(&sim), [0.0, 0.0]);
    assert!(sim.door_states[0].closed() && sim.door_states[1].closed());
}

#[test]
fn a_leaf_started_from_shut_by_the_hand_makes_its_start_sound_once() {
    let mut sim = hand_room();
    let ev = hand(&mut sim, DOOR_NOTCH);
    assert_eq!(sounds(&ev), 2, "one for each leaf: {ev:?}");
    let mut ev = hand(&mut sim, DOOR_NOTCH);
    ev.extend(wait(&mut sim, 1.5));
    assert_eq!(sounds(&ev), 0, "{ev:?}");
}

#[test]
fn a_hand_turned_back_moves_the_leaf_from_where_it_stands() {
    let mut sim = hand_room();
    hand(&mut sim, 100);
    wait(&mut sim, 0.3);
    let at = sim.door_states[0].open;
    assert!(at > 0.2 && at < 0.5, "{at}");
    hand(&mut sim, -DOOR_NOTCH);
    assert!(sim.door_states[0].target() < at, "{:?} from {at}", sim.door_states[0]);
    wait(&mut sim, 1.0);
    assert!((open(&sim)[0] - (at - 0.1)).abs() < 0.02, "{:?} from {at}", open(&sim));
}

#[test]
fn without_free_doors_the_hand_does_nothing() {
    let mut sim = hand_room();
    sim.free_doors = false;
    hand(&mut sim, 100);
    wait(&mut sim, 1.2);
    assert_eq!((open(&sim), sim.door_states[0].aim), ([0.0, 0.0], None));
}

#[test]
fn a_dead_man_an_observer_and_a_man_on_a_ladder_move_no_door() {
    let mut sim = hand_room();
    let input = Input { observer: Some([-70.0, 100.0, 100.0]), ..looking(&sim, 100) };
    sim.tick(&[input], TICK);
    assert_eq!(sim.door_states[0].aim, None, "an observer");
    let mut sim = hand_room();
    sim.players[0].hp = 0.0;
    hand(&mut sim, 100);
    assert_eq!(sim.door_states[0].aim, None, "a dead man");
    let mut sim = hand_room();
    sim.players[0].ladder = Some(OnLadder { index: 0, phase: Phase::On { y: 0.0 }, lateral: 0.0, going_up: true });
    let mut ev = Vec::new();
    sim.hand_door(0, 100, &mut ev);
    assert_eq!(sim.door_states[0].aim, None, "a man on a ladder");
}

#[test]
fn a_locked_door_does_not_move_by_hand() {
    let mut sim = hand_room();
    sim.gadgets.locked.extend([0, 1]);
    hand(&mut sim, 100);
    wait(&mut sim, 1.2);
    assert_eq!(open(&sim), [0.0, 0.0]);
}

#[test]
fn a_man_in_the_way_holds_the_leaf_the_hand_moves() {
    let mut sim = hand_room();
    let slot = sim.add_player([32.0, 0.0, 50.0]).unwrap();
    hand(&mut sim, 100);
    wait(&mut sim, 1.5);
    assert_eq!(open(&sim), [0.0, 1.0]);
    assert!(sim.door_states[0].blocked && sim.holds_leaf(0, slot));
}

#[test]
fn an_ai_man_sends_a_part_open_leaf_on() {
    // An operative's own opening, which a team's walk uses
    let mut sim = hand_room();
    hand(&mut sim, DOOR_NOTCH);
    wait(&mut sim, 1.0);
    let slot = sim.add_player([-120.0, 0.0, 100.0]).unwrap();
    sim.team_open(0, slot);
    wait(&mut sim, 1.5);
    assert_eq!(open(&sim), [1.0, 0.1], "the leaf he asks for, which lets him by");
    sim.team_open(1, slot);
    wait(&mut sim, 1.5);
    assert_eq!(open(&sim), [1.0, 1.0], "and the other where it is in his way");
}

#[test]
fn a_hostage_on_its_way_sends_a_part_open_leaf_on() {
    for steps in [DOOR_NOTCH, 5 * DOOR_NOTCH, 9 * DOOR_NOTCH] {
        let mut sim = hand_room();
        hand(&mut sim, steps);
        wait(&mut sim, 1.5);
        // The pair's doorway, which the hostage's way goes through
        for d in &mut sim.doors {
            d.portal = Some(0);
        }
        sim.npcs.push(crate::sim::characters::Npc { pos: [-40.0, 0.0, 50.0], floor: 0.0, ..Default::default() });
        let mut path = vec![([200.0, 0.0, 50.0], Some(0))];
        let mut ev = Vec::new();
        sim.walk_hostage(&mut path, 0, false, false, TICK, &mut ev);
        assert_eq!([sim.door_states[0].target(), sim.door_states[1].target()], [1.0, 1.0], "from {steps}");
    }
}

#[test]
fn the_door_ahead_takes_the_keys_and_the_pad() {
    let mut sim = hand_room();
    assert_eq!(sim.door_hand(0), DoorHandAt { pad: Some(0), key: true });
    // A locked one: the pad's taps are the door's and move nothing, the key keeps its hold (rattle, pick)
    sim.gadgets.locked.extend([0, 1]);
    assert_eq!(sim.door_hand(0), DoorHandAt { pad: Some(0), key: false });
    sim.gadgets.locked.clear();
    sim.players[0].player = Player::new([-600.0, 0.0, 100.0]);
    assert_eq!(sim.door_hand(0), DoorHandAt::default(), "out of reach");
}

#[test]
fn the_same_input_a_tick_later_has_no_hand_in_it() {
    assert_eq!(Input { door: 30, ..Input::default() }.held().door, 0);
    assert_eq!(Input { door: 30, ..Input::default() }.let_go().door, 0);
}

#[test]
fn a_door_under_the_crosshair_past_the_use_keys_own_reach_still_takes_the_hand() {
    // By the mission rules of the use key a press works a door from nearer than it is looked at from
    let mut sim = hand_room();
    sim.charge_rules = true;
    sim.players[0].player = Player::new([-170.0, 0.0, 100.0]);
    sim.tick(&[looking(&sim, 0)], TICK);
    assert_eq!(sim.use_action(0, [1.0, 0.0, 0.0], false), None, "a press does nothing from here");
    assert_eq!(sim.door_hand(0), DoorHandAt { pad: Some(0), key: true });
}

#[test]
fn a_leaf_the_hand_opens_stops_before_a_man_past_the_part_that_swings_through_people() {
    let mut sim = hand_room();
    hand(&mut sim, 3 * DOOR_NOTCH);
    wait(&mut sim, 1.5);
    let slot = sim.add_player([95.0, 0.0, 25.0]).unwrap();
    hand(&mut sim, 100);
    wait(&mut sim, 2.0);
    let at = sim.door_states[0].open;
    assert!(at > 0.45 && at < 0.75, "{at}");
    assert!(sim.holds_leaf(0, slot), "an AI man in its way steps back from it");
    // Out of the way, it goes on where the hand sent it
    sim.players[slot].player = Player::new([900.0, 0.0, 900.0]);
    wait(&mut sim, 2.0);
    assert_eq!(sim.door_states[0].open, 1.0);
}

#[test]
fn a_leaf_the_hand_shuts_stops_before_a_man() {
    let mut sim = hand_room();
    hand(&mut sim, 100);
    wait(&mut sim, 2.0);
    sim.add_player([60.0, 0.0, 80.0]).unwrap();
    hand(&mut sim, -100);
    wait(&mut sim, 2.0);
    let at = sim.door_states[0].open;
    assert!(at > 0.5 && at < 0.8, "{at}");
}

#[test]
fn an_opening_notch_never_shuts_the_other_leaf_and_a_shutting_one_never_opens_it() {
    let mut sim = hand_room();
    hand(&mut sim, DOOR_NOTCH);
    wait(&mut sim, 1.0);
    let slot = sim.add_player([-500.0, 0.0, 500.0]).unwrap();
    sim.team_open(1, slot);
    wait(&mut sim, 1.5);
    assert_eq!(open(&sim), [0.1, 1.0]);
    hand(&mut sim, DOOR_NOTCH);
    wait(&mut sim, 1.5);
    assert_eq!(open(&sim), [0.2, 1.0]);
    sim.door_states[1] = DoorState::default();
    hand(&mut sim, -DOOR_NOTCH);
    wait(&mut sim, 1.5);
    assert_eq!(open(&sim), [0.1, 0.0]);
}

#[test]
fn an_ai_mans_use_sends_a_part_open_leaf_on_and_a_players_shuts_it() {
    for (ai, want) in [(true, 1.0), (false, 0.0)] {
        let mut sim = hand_room();
        hand(&mut sim, 5 * DOOR_NOTCH);
        wait(&mut sim, 1.5);
        sim.players[0].ai_played = ai;
        let press = Input { use_key: true, ..looking(&sim, 0) };
        sim.tick(&[press], TICK);
        wait(&mut sim, 1.5);
        assert_eq!(sim.door_states[0].open, want, "AI-played {ai}");
    }
}

#[test]
fn a_ledge_in_reach_keeps_the_use_key() {
    crate::ledge::TEST_TRAVEL.with(|t| t.set(Some(crate::ledge::Travel { frames: 76.0, forward: 1.07, up: 1.157 })));
    // A ledge between him and the door, which is past the use key's own reach
    let mut sim = pair(true);
    sim.world.add_ledge_across_z(-130.0, 90.0, 70.0, 0.0, 200.0);
    (sim.free_doors, sim.charge_rules, sim.ledge_climb, sim.ledge_measure) = (true, true, true, true);
    sim.players[0].player = Player::new([-170.0, 0.0, 100.0]);
    for _ in 0..30 {
        sim.tick(&[looking(&sim, 0)], TICK);
    }
    assert!(sim.ledge_in_front(0), "the ledge is in reach: {:?}", sim.players[0].player.pos);
    assert_eq!(sim.door_hand(0), DoorHandAt { pad: Some(0), key: false });
}
