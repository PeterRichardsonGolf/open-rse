//! A door waits for the man's hand: the motion of opening it is played out, then the leaf turns (`Sim::operating_door`)

use super::*;
use super::doornote::DoorBy;
use super::tests::{demo, demo_door};
use crate::action_bar::ActionId;
use crate::mission::Alertness;
use crate::sim::aim::MP5K;

/// The seconds of a motion by its own file, none without the game's data
fn length(motion: &str) -> Option<f32> {
    let frames = match motion {
        "tau_opn" => 50.0,
        "tac_dr" => 24.0,
        _ => 17.0,
    };
    crate::sim::characters::load_motion(motion).map(|_| frames / crate::motion::MOTION_FPS)
}

fn look_at(sim: &Sim, door: usize) -> (u16, u16) {
    let (eye, at) = (sim.eye(0), sim.doors[door].center(sim.door_states[door].open));
    let d = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]];
    let len = d.iter().map(|v| v * v).sum::<f32>().sqrt();
    (quantize((-d[0] / len).atan2(d[2] / len).to_degrees()), quantize((d[1] / len).clamp(-1.0, 1.0).asin().to_degrees()))
}

/// The demo room with a door in reach straight ahead of the player, who looks at it; the rule on
fn room() -> Sim {
    let mut sim = demo();
    (sim.operating_door, sim.motion_clock, sim.door_sounds) = (true, true, true);
    sim.doors.push(demo_door([0.0, 0.0, -200.0]));
    sim.door_states.push(crate::door::DoorState::default());
    sim.players[0].look = look_at(&sim, 0);
    sim
}

fn standing(sim: &Sim) -> Input {
    let (yaw, pitch) = sim.players[0].look;
    Input { yaw, pitch, ..Input::default() }
}

fn step(sim: &mut Sim, input: Input, seconds: f32) -> Vec<Event> {
    (0..(seconds / TICK).round() as usize).flat_map(|_| sim.tick(&[input], TICK)).collect()
}

/// A tap of use
fn press(sim: &mut Sim) -> Vec<Event> {
    let input = Input { use_key: true, ..standing(sim) };
    sim.tick(&[input], TICK)
}

fn sounds(ev: &[Event]) -> usize {
    ev.iter().filter(|e| matches!(e, Event::Sound { name, .. } if name.starts_with("C_DR"))).count()
}

#[test]
fn a_press_of_use_turns_the_leaf_and_sounds_only_when_the_motion_is_past() {
    let Some(long) = length("tau_dr") else { return };
    let mut sim = room();
    let ev = press(&mut sim);
    assert_eq!((sim.door_states[0].open, sim.door_states[0].opening, sounds(&ev)), (0.0, false, 0));
    let input = standing(&sim);
    let ev = step(&mut sim, input, long - 2.0 * TICK);
    assert_eq!((sim.door_states[0].opening, sounds(&ev)), (false, 0), "still shut");
    let ev = step(&mut sim, input, 4.0 * TICK);
    assert!(sim.door_states[0].opening && sim.door_states[0].open > 0.0 && sounds(&ev) == 1, "{:?} {ev:?}", sim.door_states[0]);
}

#[test]
fn a_crouched_man_takes_his_own_longer_motion() {
    let (Some(up), Some(down)) = (length("tau_dr"), length("tac_dr")) else { return };
    assert!(down > up);
    let mut sim = room();
    let input = Input { crouch: true, ..standing(&sim) };
    step(&mut sim, input, 1.0);
    sim.players[0].look = look_at(&sim, 0);
    let input = Input { crouch: true, ..standing(&sim) };
    sim.tick(&[Input { use_key: true, ..input }], TICK);
    step(&mut sim, input, down - 2.0 * TICK);
    assert!(!sim.door_states[0].opening, "shut through the crouched motion");
    step(&mut sim, input, 4.0 * TICK);
    assert!(sim.door_states[0].opening);
}

#[test]
fn shutting_takes_as_long() {
    let Some(long) = length("tau_dr") else { return };
    let mut sim = room();
    sim.door_states[0] = crate::door::DoorState { open: 1.0, opening: true, ..Default::default() };
    sim.world.set_door_open(0, 1.0);
    sim.players[0].look = look_at(&sim, 0);
    press(&mut sim);
    let input = standing(&sim);
    step(&mut sim, input, long - 2.0 * TICK);
    assert_eq!((sim.door_states[0].open, sim.door_states[0].opening), (1.0, true));
    step(&mut sim, input, 4.0 * TICK);
    assert!(!sim.door_states[0].opening && sim.door_states[0].open < 1.0);
}

#[test]
fn both_leaves_of_a_double_door_turn_together_after_the_motion() {
    let Some(long) = length("tau_dr") else { return };
    let mut sim = super::double_doors_tests::pair(true);
    (sim.operating_door, sim.motion_clock) = (true, true);
    sim.players[0].look = look_at(&sim, 0);
    press(&mut sim);
    assert_eq!([sim.door_states[0].opening, sim.door_states[1].opening], [false, false]);
    let input = standing(&sim);
    step(&mut sim, input, long + 2.0 * TICK);
    assert_eq!([sim.door_states[0].opening, sim.door_states[1].opening], [true, true]);
}

#[test]
fn until_the_leaf_turns_he_fires_nothing_reloads_nothing_and_changes_nothing_but_walks() {
    let Some(long) = length("tau_dr") else { return };
    let mut sim = room();
    sim.players[0].ammo = 5;
    let at = sim.players[0].player.pos;
    press(&mut sim);
    let busy = Input { fire: true, reload: true, grenade: true, right: true, ..standing(&sim) };
    step(&mut sim, busy, long - 4.0 * TICK);
    let p = &sim.players[0];
    assert_eq!((p.ammo, p.reload_until, p.equipped_grenade, p.gun_trigger), (5, None, false, false));
    assert!(p.player.pos != at, "he walked");
    let input = standing(&sim);
    step(&mut sim, input, 6.0 * TICK);
    let input = Input { reload: true, ..standing(&sim) };
    sim.tick(&[input], TICK);
    assert!(sim.players[0].reload_until.is_some(), "free again");
}

#[test]
fn the_players_man_who_walks_350_away_leaves_the_door_shut_and_turning_round_does_not() {
    let Some(long) = length("tau_dr") else { return };
    // Far off while he walks
    let mut sim = room();
    press(&mut sim);
    let mut input = standing(&sim);
    input.back = true;
    sim.players[0].player.pos[2] -= 400.0;
    step(&mut sim, input, long + 4.0 * TICK);
    assert!(!sim.door_states[0].opening, "walked away: it stays");
    // Turned round, standing
    let mut sim = room();
    press(&mut sim);
    let mut input = standing(&sim);
    input.yaw = input.yaw.wrapping_add(1 << 15);
    step(&mut sim, input, long + 4.0 * TICK);
    assert!(sim.door_states[0].opening, "turned away: it opens");
    // A man the AI plays is not tied to it
    let mut sim = room();
    press(&mut sim);
    sim.players[0].ai_played = true;
    let mut input = standing(&sim);
    input.back = true;
    sim.players[0].player.pos[2] -= 400.0;
    step(&mut sim, input, long + 4.0 * TICK);
    assert!(sim.door_states[0].opening, "the AI's man");
}

#[test]
fn the_hand_on_the_door_follows_at_once_and_a_tap_of_use_waits() {
    if length("tau_dr").is_none() {
        return;
    }
    let mut sim = room();
    sim.free_doors = true;
    sim.tick(&[Input { door: 10, ..standing(&sim) }], TICK);
    assert!(sim.door_states[0].open > 0.0, "the notch moved the leaf on its own tick");
    let mut sim = room();
    sim.free_doors = true;
    press(&mut sim);
    assert_eq!((sim.door_states[0].open, sim.door_states[0].opening), (0.0, false));
    // The hand on the leaf meanwhile takes it: the press is not worked after it
    sim.tick(&[Input { door: 10, ..standing(&sim) }], TICK);
    let input = standing(&sim);
    step(&mut sim, input, 1.5);
    assert!((sim.door_states[0].open - 0.1).abs() < 1e-3, "{:?}", sim.door_states[0]);
}

#[test]
fn a_teams_opening_asked_every_tick_opens_once_after_the_motion() {
    let Some(long) = length("tau_dr") else { return };
    for double in [false, true] {
        let mut sim = room();
        sim.double_doors = double;
        let mut waited = 0.0;
        while !sim.door_states[0].opening {
            sim.team_open(0, 0);
            sim.tick(&[Input::default()], TICK);
            waited += TICK;
            assert!(waited < 2.0 * long, "never opened");
        }
        assert!(waited > long, "after {waited}");
        for _ in 0..30 {
            sim.team_open(0, 0);
            sim.tick(&[Input::default()], TICK);
        }
        assert!(sim.door_states[0].opening && sim.door_uses.is_empty());
    }
}

#[test]
fn an_aim_at_a_shut_door_waits_and_at_one_already_ajar_moves_at_once() {
    let Some(long) = length("tau_dr") else { return };
    let mut sim = room();
    sim.free_doors = true;
    for _ in 0..(long / TICK) as usize {
        assert!(sim.set_door_aim(0, 0, 0.25));
        sim.tick(&[standing(&sim)], TICK);
    }
    assert_eq!(sim.door_states[0].open, 0.0, "asked every tick, it is not begun again, and the leaf stands");
    let input = standing(&sim);
    step(&mut sim, input, 1.0);
    assert!(sim.door_states[0].open > 0.2, "{:?}", sim.door_states[0]);
    assert!(sim.set_door_aim(0, 0, 0.75));
    assert_eq!(sim.door_states[0].aim, Some(0.75), "wider at once");
    // Shutting it takes the motion again
    step(&mut sim, input, 1.0);
    assert!(sim.set_door_aim(0, 0, 0.0));
    assert_eq!(sim.door_states[0].aim, None.or(sim.door_states[0].aim.filter(|&a| a > 0.0)), "not turned back yet");
    step(&mut sim, input, 1.5);
    assert!(sim.door_states[0].closed(), "{:?}", sim.door_states[0]);
}

#[test]
fn the_bar_fills_from_nothing_to_whole_over_the_motion() {
    let Some(long) = length("tau_dr") else { return };
    let mut sim = room();
    press(&mut sim);
    let bar = sim.action_bar(0).expect("a bar");
    assert_eq!((bar.id, bar.fill), (ActionId::Door, 0.0));
    let input = standing(&sim);
    step(&mut sim, input, long / 2.0);
    let fill = sim.action_bar(0).expect("half way").fill;
    assert!((fill - 0.5).abs() < 0.05, "{fill}");
    // The watched man's is the same
    sim.players[0].ai_played = true;
    assert_eq!(sim.action_bar(0).map(|b| b.id), Some(ActionId::Door));
    step(&mut sim, input, long);
    assert!(sim.action_bar(0).is_none());
}

#[test]
fn a_man_who_goes_down_loses_it() {
    let Some(long) = length("tau_dr") else { return };
    let mut sim = room();
    press(&mut sim);
    sim.players[0].hp = 0.0;
    sim.players[0].respawn_at = Some(sim.time + 100.0);
    let input = standing(&sim);
    step(&mut sim, input, long + 4.0 * TICK);
    assert!(!sim.door_states[0].opening && sim.door_uses.is_empty());
}

#[test]
fn a_change_of_stance_starts_the_motion_over() {
    let (Some(up), Some(down)) = (length("tau_dr"), length("tac_dr")) else { return };
    let mut sim = room();
    press(&mut sim);
    let input = standing(&sim);
    step(&mut sim, input, up - 4.0 * TICK);
    let input = Input { crouch: true, ..input };
    step(&mut sim, input, down - 4.0 * TICK);
    assert!(!sim.door_states[0].opening, "begun again from the crouch");
}

#[test]
fn a_character_takes_the_terrorists_motion_and_a_hostage_the_others() {
    let (Some(plain), Some(long)) = (length("tau_dr"), length("tau_opn")) else { return };
    assert!(long > 2.0 * plain);
    for (terrorist, takes) in [(true, long), (false, plain)] {
        let mut sim = room();
        let mind = terrorist.then(|| terrorist::Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3));
        sim.npcs.push(characters::Npc { pos: [0.0, 0.0, -100.0], stance: Some(crate::mission::Stance::Stand), mind, ..Default::default() });
        assert!(sim.wait_for_hand(DoorBy::Npc(0), 0, door_wait::Work::Npc));
        assert_eq!(sim.door_uses[0].seconds, takes, "{}", sim.door_uses[0].motion);
    }
}

#[test]
fn an_automatic_door_an_object_and_a_picked_lock_are_as_before() {
    let mut sim = room();
    sim.doors[0].anim = Some(crate::door::Anim { repeat: crate::door::Repeat::Once, speed: 1.0, amount: 1.0, object: true, at_start: false });
    assert!(!sim.wait_for_hand(DoorBy::Slot(0), 0, door_wait::Work::Press), "an animated object is used at the press");
    // Without the rule nothing waits
    let mut sim = room();
    sim.operating_door = false;
    press(&mut sim);
    assert!(sim.door_states[0].opening && sim.door_uses.is_empty());
}
