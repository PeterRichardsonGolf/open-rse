//! A plan's search from a point: the team runs its search, and the plan goes on once it ends

use super::*;
use crate::plan::holds::Hold;

fn steps(code: i32) -> Vec<Step> {
    vec![mv(-300.0, -100.0), Extra::Search { code }.step(), mv(300.0, -200.0)]
}

fn search_team(code: i32) -> (Sim, Squad) {
    let (mut sim, squad) = two_teams(0, 2, (-300.0, -200.0), &steps(code));
    sim.team_search = true;
    (sim, squad)
}

/// The player's own team, watched, in cl01's pocket of rooms, where a search takes a while: the box room is
/// all in view at the first look. None without the game's data
fn slow(code: i32) -> Option<(Sim, Squad)> {
    let (mut sim, _) = super::super::super::tests::level("cl01")?;
    sim.gadgets.locked.clear();
    sim.npcs.retain(|n| n.mind.is_none());
    sim.rules = None;
    (sim.team_search, sim.rooms_fully_seen) = (true, true);
    let at = [24540.0, 32768.0, 33940.0];
    let feet = [at[0], sim.world.ground_at(at[0], at[2], at[1] + 100.0).unwrap_or(at[1]), at[2]];
    sim.players[HUMAN].player = crate::collision::Player::new(feet);
    let mut squad = Squad::new(Some(Navigation::for_squad_from(&sim, "data/map/cl01/cl01.map", &[feet])));
    squad.enlist_at(&mut sim, HUMAN, &[[feet[0] - 100.0, feet[1], feet[2] - 90.0]], 1);
    squad.set_plan(0, &[Extra::Search { code }.step(), Step::MoveTo { at: feet, flag: 1 }], false);
    assert!(squad.observe(&mut sim, HUMAN).is_some());
    Some((sim, squad))
}

fn walked_on(sim: &Sim, squad: &Squad) -> bool {
    flat(lead(sim, &squad.others[0]), [300.0, 0.0, -200.0]) < 150.0
}

/// What the telemetry said of the search, as (what, detail)
fn searches(squad: &Squad) -> Vec<(&'static str, String)> {
    squad.events.iter().filter_map(|e| match e {
        AiEvent::Team { step, what, detail, .. } if step == "Search" => Some((*what, detail.clone())),
        _ => None,
    }).collect()
}

fn ended(squad: &Squad, why: &str) -> bool {
    searches(squad).iter().any(|(what, detail)| *what == "end" && detail.contains(why))
}

#[test]
fn a_search_from_a_point_runs_until_there_is_nothing_left_and_the_plan_goes_on() {
    let (mut sim, mut squad) = search_team(-1);
    go(&mut sim, &mut squad, 90.0);
    assert!(searches(&squad).iter().any(|s| s.0 == "start"), "{:?}", told(&squad));
    assert!(ended(&squad, "why=swept"), "{:?}", searches(&squad));
    assert!(walked_on(&sim, &squad), "{:?}", told(&squad));
}

#[test]
fn a_search_with_a_time_ends_on_it_and_the_plan_goes_on() {
    let Some((mut sim, mut squad)) = slow(Hold::Time(3).code()) else { return };
    go(&mut sim, &mut squad, 2.0);
    assert!(!ended(&squad, "why="), "{:?}", searches(&squad));
    go(&mut sim, &mut squad, 3.0);
    assert!(ended(&squad, "why=trigger"), "{:?}", searches(&squad));
    assert!(!squad.team.search_hold);
    go(&mut sim, &mut squad, 40.0);
    assert!(told(&squad).iter().any(|(step, _)| step == "MoveTo"), "the plan goes on: {:?}", told(&squad));
}

#[test]
fn a_search_ended_by_a_go_code_goes_on_searching_until_it_is_given() {
    let Some((mut sim, mut squad)) = slow(1) else { return };
    go(&mut sim, &mut squad, 6.0);
    assert!(!ended(&squad, "why="), "{:?}", searches(&squad));
    squad.command(&mut sim, HUMAN, Command::GoCode(1));
    go(&mut sim, &mut squad, 6.0);
    assert!(ended(&squad, "why=trigger"), "{:?}", searches(&squad));
}

#[test]
fn the_players_own_team_and_a_watched_team_search_from_a_point_the_same_way() {
    for watched in [false, true] {
        let (mut sim, mut squad) = room(2);
        sim.team_search = true;
        squad.set_plan(0, &steps(-1), !watched);
        if watched {
            assert!(squad.observe(&mut sim, HUMAN).is_some());
        } else {
            sim.players[HUMAN].player.pos = [-300.0, 0.0, -100.0];
        }
        go(&mut sim, &mut squad, 60.0);
        assert!(searches(&squad).iter().any(|s| s.0 == "start"), "watched {watched}: {:?}", told(&squad));
        assert!(ended(&squad, "why=swept"), "watched {watched}: {:?}", searches(&squad));
        assert!(!squad.team.search_hold, "watched {watched}: the team is not held after it");
    }
}

#[test]
fn a_meeting_point_that_ends_a_search_keeps_the_other_team_from_the_start() {
    let meet = Hold::Meet { n: 1, nth: 0 }.code();
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -300.0), &[mv(-300.0, 300.0), Extra::Search { code: meet }.step()]);
    sim.team_search = true;
    let mut t = squad.sibling();
    assert_eq!(t.raise_team(&mut sim, &[[300.0, 0.0, -200.0]], 0.0).len(), 1);
    t.set_plan(2, &[Step::WaitFor { code: meet }, mv(300.0, 200.0)], false);
    squad.add_team(t);
    go(&mut sim, &mut squad, 1.0);
    assert!(flat(lead(&sim, &squad.others[1]), [300.0, 0.0, -200.0]) < 50.0, "it waits for the team that is still on its way: {:?}", told(&squad));
}

#[test]
fn a_search_that_cannot_start_leaves_the_points_wait_in_force() {
    let (mut sim, mut squad) = search_team(1);
    sim.team_search = false;
    go(&mut sim, &mut squad, 10.0);
    assert!(!walked_on(&sim, &squad), "{:?}", told(&squad));
    squad.command(&mut sim, HUMAN, Command::GoCode(1));
    go(&mut sim, &mut squad, 10.0);
    assert!(walked_on(&sim, &squad), "{:?}", told(&squad));
}

#[test]
fn a_go_code_given_on_the_walk_to_the_search_point_leaves_nothing_to_search_for() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -300.0), &[mv(300.0, 300.0), mv(-300.0, -300.0), mv(300.0, 300.0), Extra::Search { code: 1 }.step(), mv(300.0, -200.0)]);
    (sim.team_search, sim.plan_execution) = (true, true);
    go(&mut sim, &mut squad, 0.2);
    squad.command(&mut sim, HUMAN, Command::GoCode(1));
    go(&mut sim, &mut squad, 40.0);
    assert!(searches(&squad).is_empty(), "{:?}", searches(&squad));
    assert!(walked_on(&sim, &squad), "{:?}", told(&squad));
}

#[test]
fn a_plans_search_the_player_stops_holds_the_team() {
    for player in [false, true] {
        let Some((mut sim, mut squad)) = slow(Hold::Time(30).code()) else { return };
        go(&mut sim, &mut squad, 1.0);
        let team = &mut squad.others[0];
        team.stop_search(&mut sim, player);
        assert_eq!(team.team.search_hold, player, "as after any search of that team");
        assert!(matches!(team.order, Order::Go { .. }), "it stands where it is: {player}");
    }
}

#[test]
fn a_search_ordered_over_a_plans_search_no_longer_ends_on_the_plans_end() {
    let Some((mut sim, mut squad)) = slow(Hold::Time(3).code()) else { return };
    go(&mut sim, &mut squad, 1.0);
    squad.others[0].begin_search(&sim, false);
    go(&mut sim, &mut squad, 6.0);
    assert!(!ended(&squad, "why=trigger"), "{:?}", searches(&squad));
}
