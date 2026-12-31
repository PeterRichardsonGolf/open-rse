//! The way a plan takes a door: opened, breached, or flashed, then the room behind cleared

use super::*;
use crate::plan::holds::Way;

/// The door at z = 100, and where the team stands before it
const DOOR: V3 = [0.0, 0.0, 100.0];

fn steps(way: Way) -> Vec<Step> {
    vec![mv(0.0, -100.0), Extra::Way { way, door: DOOR }.step(), Extra::Clear { door: DOOR }.step(), mv(-300.0, -200.0)]
}

/// Team 1 of `n` before the wide door, carrying nothing
fn door_team(n: usize, way: Way) -> (Sim, Squad) {
    let (mut sim, squad) = two_teams(0, n, (0.0, -200.0), &steps(way));
    add_wide_door(&mut sim, 100.0);
    for m in &squad.others[0].members {
        sim.players[m.slot].grenades_left = 0;
        sim.equip(m.slot, &[]);
    }
    (sim, squad)
}

/// Runs, and what burst
fn run(sim: &mut Sim, squad: &mut Squad, seconds: f32) -> usize {
    go(sim, squad, seconds).iter().filter(|e| matches!(e, Event::Flash { .. })).count()
}

fn opened(sim: &Sim) -> bool {
    sim.door_states[0].opening || sim.door_states[0].open > 0.0
}

fn done(squad: &Squad, step: &str) -> bool {
    told(squad).contains(&(step.to_string(), "done"))
}

fn said(squad: &Squad, words: &str) -> bool {
    detail_of(squad, "info").iter().any(|d| d.contains(words))
}

#[test]
fn a_door_taken_by_opening_it_is_opened_and_the_room_cleared_and_the_plan_goes_on() {
    let (mut sim, mut squad) = door_team(3, Way::Open);
    assert_eq!(run(&mut sim, &mut squad, 40.0), 0);
    assert!(opened(&sim), "{:?}", told(&squad));
    assert!(done(&squad, "ManipulateObject") && done(&squad, "ClearRoom"), "{:?}", told(&squad));
}

#[test]
fn a_door_taken_with_a_flashbang_has_one_thrown_through_it_and_the_room_cleared() {
    let (mut sim, mut squad) = door_team(3, Way::Flash);
    let slot = squad.others[0].members[1].slot;
    carry(&mut sim, slot, GrenadeDef::flashbang(), 2);
    assert_eq!(run(&mut sim, &mut squad, 40.0), 1, "{:?}", told(&squad));
    assert_eq!(sim.players[slot].grenades_left, 1);
    assert!(done(&squad, "GrenadeRoom") && done(&squad, "ClearRoom"), "{:?}", told(&squad));
}

#[test]
fn a_door_taken_by_breaching_it_has_the_charge_set_on_it_and_the_room_cleared() {
    // As a breach step of a plan file is tried: from the same place, at the same door
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -300.0), &[Extra::Way { way: Way::Breach, door: DOOR }.step(), Extra::Clear { door: DOOR }.step(), mv(-300.0, -200.0)]);
    add_wide_door(&mut sim, 100.0);
    leaves_in_world(&mut sim, &[100.0]);
    arm_team(&mut sim, &squad.others[0]);
    run(&mut sim, &mut squad, 40.0);
    assert!(!said(&squad, "instead"), "{:?}", detail_of(&squad, "info"));
    assert!(sim.gadgets.blown.contains(&0), "the door was blown: {:?} {:?}", told(&squad), detail_of(&squad, "skipped"));
    assert!(done(&squad, "BreachDoor") && done(&squad, "ClearRoom"), "{:?} {:?}", told(&squad), detail_of(&squad, "skipped"));
}

#[test]
fn a_team_without_the_gear_for_the_way_opens_the_door_and_says_so() {
    for (way, words) in [(Way::Flash, "no one carries a flashbang: the door is opened instead"), (Way::Breach, "no breaching charge on the team: the door is opened instead")] {
        let (mut sim, mut squad) = door_team(3, way);
        assert_eq!(run(&mut sim, &mut squad, 40.0), 0, "{way:?}");
        assert!(said(&squad, words), "{way:?} {:?}", detail_of(&squad, "info"));
        assert!(opened(&sim), "{way:?} {:?}", told(&squad));
        assert!(done(&squad, "ManipulateObject") && done(&squad, "ClearRoom"), "{way:?} {:?}", told(&squad));
    }
}

#[test]
fn a_way_at_no_door_is_skipped_and_the_plan_goes_on() {
    let far = [3000.0, 0.0, 3000.0];
    let (mut sim, mut squad) = two_teams(0, 2, (0.0, -200.0), &[Extra::Way { way: Way::Open, door: far }.step(), Extra::Clear { door: far }.step(), mv(-300.0, -200.0)]);
    run(&mut sim, &mut squad, 10.0);
    let skipped = detail_of(&squad, "skipped");
    assert_eq!(skipped.iter().filter(|d| d.contains("no door near the point")).count(), 2, "{skipped:?}");
    assert!(flat(lead(&sim, &squad.others[0]), [-300.0, 0.0, -200.0]) < 150.0);
}

#[test]
fn the_players_own_team_and_a_watched_team_take_a_door_the_same_way() {
    for watched in [false, true] {
        let (mut sim, mut squad) = room(2);
        add_wide_door(&mut sim, 100.0);
        squad.set_plan(0, &steps(Way::Open), !watched);
        if watched {
            assert!(squad.observe(&mut sim, HUMAN).is_some());
        } else {
            // His own team follows his lead: it is at the door's point already
            sim.players[HUMAN].player.pos = [0.0, 0.0, -100.0];
        }
        run(&mut sim, &mut squad, 40.0);
        assert!(opened(&sim), "watched {watched}: {:?}", told(&squad));
        assert!(done(&squad, "ManipulateObject") && done(&squad, "ClearRoom"), "watched {watched}: {:?}", told(&squad));
    }
}

#[test]
fn a_way_interrupted_is_still_the_plans_way_when_it_comes_round_again() {
    let (mut sim, mut squad) = door_team(2, Way::Open);
    for _ in 0..600 {
        go(&mut sim, &mut squad, TICK);
        if squad.others[0].team.cur.as_ref().is_some_and(|r| matches!(r.item.step, Step::ManipulateObject { .. })) {
            break;
        }
    }
    squad.others[0].push_front(mv(0.0, -200.0));
    let queued = &squad.others[0].team.queue[1].step;
    assert!(matches!(Extra::of(queued), Some(Extra::Way { .. })), "{queued:?}");
}

#[test]
fn a_door_step_of_a_plan_file_takes_the_door_of_its_name_whatever_the_team_stacked_at_before() {
    let (mut sim, mut squad) = two_teams(0, 2, (0.0, -200.0), &[]);
    add_door(&mut sim, [0.0, 0.0, 100.0]);
    add_door(&mut sim, [400.0, 0.0, 100.0]);
    let name = sim.doors[0].name.clone();
    squad.others[0].set_plan(1, &[Step::ManipulateObject { name }], false);
    squad.others[0].team.stack_first = Some(1);
    go(&mut sim, &mut squad, 20.0);
    assert!(sim.door_states[0].opening || sim.door_states[0].open > 0.0, "{:?}", told(&squad));
    assert!(!sim.door_states[1].opening && sim.door_states[1].open == 0.0);
}
