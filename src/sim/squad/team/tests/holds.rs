use super::*;
use crate::plan::holds::Hold;

fn meet(n: u8, nth: u16) -> i32 {
    Hold::Meet { n, nth }.code()
}

fn wait(code: i32) -> Step {
    Step::WaitFor { code }
}

/// The box room, the player's team following, team 1 at the left running `a` and team 2 at the right running `b`
fn three_teams(a: &[Step], b: &[Step]) -> (Sim, Squad) {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), a);
    let mut other = squad.sibling();
    assert_eq!(other.raise_team(&mut sim, &[[300.0, 0.0, -200.0]], 0.0).len(), 1);
    other.set_plan(2, b, false);
    squad.add_team(other);
    (sim, squad)
}

/// (time, team, what, words) of each line about a wait
fn waits(squad: &Squad) -> Vec<(f32, u32, &'static str, String)> {
    squad.events.iter().filter_map(|e| match e {
        AiEvent::Team { t, team, step, what, detail, .. } if step == "Wait" => Some((*t, *team, *what, detail.clone())),
        _ => None,
    }).collect()
}

fn over(squad: &Squad, team: u32) -> Option<(f32, String)> {
    waits(squad).into_iter().find(|w| w.1 == team && w.2 == "over").map(|w| (w.0, w.3))
}

fn waits_at(squad: &Squad, team: usize, code: i32) -> bool {
    squad.others[team].team.current() == Some(&wait(code))
}

#[test]
fn teams_at_a_meeting_point_go_on_in_the_same_tick_once_all_are_there() {
    let m = meet(1, 0);
    let (mut sim, mut squad) = three_teams(&[wait(m), mv(-300.0, 100.0)], &[mv(300.0, 250.0), mv(-200.0, 250.0), mv(300.0, 0.0), wait(m), mv(300.0, 100.0)]);
    go(&mut sim, &mut squad, 2.0);
    assert!(waits_at(&squad, 0, m), "{:?}", squad.others[0].team.current());
    assert!(over(&squad, 1).is_none());
    let line = squad.others[0].line(&sim, None);
    assert_eq!((line.hold.as_deref(), line.action.as_str()), (Some("MEET-1"), "MEET-1"));
    go(&mut sim, &mut squad, 20.0);
    let (a, b) = (over(&squad, 1).expect("team 1 went on"), over(&squad, 2).expect("team 2 went on"));
    assert_eq!(a.0, b.0, "{:?}", waits(&squad));
    assert!(a.1.contains("all there"), "{a:?}");
    assert!(waits(&squad).iter().any(|w| w.1 == 1 && w.2 == "begun" && w.3 == "meeting point 1, waiting for GREEN"), "{:?}", waits(&squad));
    assert!(flat(lead(&sim, &squad.others[0]), [-300.0, 0.0, 100.0]) < 120.0);
    assert!(flat(lead(&sim, &squad.others[1]), [300.0, 0.0, 100.0]) < 120.0);
}

#[test]
fn the_second_visit_of_a_number_meets_the_second_and_a_team_that_has_passed_is_not_waited_for() {
    // Team 2 has the number once only: team 1's second visit waits for no one
    let (mut sim, mut squad) = three_teams(&[wait(meet(1, 0)), wait(meet(1, 1)), mv(-300.0, 100.0)], &[wait(meet(1, 0))]);
    go(&mut sim, &mut squad, 8.0);
    assert!(flat(lead(&sim, &squad.others[0]), [-300.0, 0.0, 100.0]) < 120.0, "{:?}", waits(&squad));
    assert!(waits(&squad).iter().any(|w| w.1 == 1 && w.3 == "meeting point 1: no one else to wait for"), "{:?}", waits(&squad));
}

/// Team 2 is on a long way to meeting point 1, and team 1 waits there for it
fn one_waits() -> (Sim, Squad) {
    let m = meet(1, 0);
    let (mut sim, mut squad) = three_teams(&[wait(m), mv(-300.0, 100.0)], &[mv(300.0, 250.0), mv(-200.0, 250.0), mv(300.0, -250.0), mv(-200.0, -250.0), wait(m)]);
    go(&mut sim, &mut squad, 2.0);
    assert!(waits_at(&squad, 0, m));
    (sim, squad)
}

fn gone_on(sim: &Sim, squad: &Squad) -> bool {
    flat(lead(sim, &squad.others[0]), [-300.0, 0.0, 100.0]) < 120.0
}

#[test]
fn a_team_that_is_dead_is_not_waited_for() {
    let (mut sim, mut squad) = one_waits();
    let slot = squad.others[1].members[0].slot;
    sim.players[slot].hp = 0.0;
    go(&mut sim, &mut squad, 8.0);
    assert!(gone_on(&sim, &squad), "{:?}", waits(&squad));
}

#[test]
fn a_team_ordered_on_past_its_points_does_not_leave_the_others_standing() {
    let (mut sim, mut squad) = one_waits();
    // The player's order to go on, one point at a time
    while squad.others[1].skip_waypoint() {}
    go(&mut sim, &mut squad, 8.0);
    assert!(gone_on(&sim, &squad), "{:?}", waits(&squad));
}

#[test]
fn a_team_whose_point_cannot_be_reached_stands_there_as_arrived_and_no_one_is_left_waiting() {
    let m = meet(1, 0);
    let (mut sim, mut squad) = three_teams(&[wait(m), mv(-300.0, 100.0)], &[mv(9000.0, 9000.0), wait(m)]);
    go(&mut sim, &mut squad, 15.0);
    assert!(gone_on(&sim, &squad), "{:?} {:?}", waits(&squad), told(&squad));
}

#[test]
fn teams_that_wait_for_each_other_in_a_circle_are_let_go() {
    let (mut sim, mut squad) = three_teams(&[wait(meet(1, 0)), wait(meet(2, 0)), mv(-300.0, 100.0)], &[wait(meet(2, 0)), wait(meet(1, 0)), mv(300.0, 100.0)]);
    go(&mut sim, &mut squad, 10.0);
    assert!(gone_on(&sim, &squad), "{:?}", waits(&squad));
    assert!(flat(lead(&sim, &squad.others[1]), [300.0, 0.0, 100.0]) < 120.0);
    assert!(waits(&squad).iter().any(|w| w.3.contains("wait for each other")), "{:?}", waits(&squad));
}

#[test]
fn the_players_own_team_counts_when_the_player_gets_to_the_point() {
    let m = meet(3, 0);
    let (mut sim, mut squad) = two_teams(1, 1, (-300.0, -200.0), &[wait(m), mv(-300.0, 100.0)]);
    let start = sim.players[HUMAN].player.pos;
    let far = [start[0], start[1], start[2] + 600.0];
    squad.set_plan(0, &[Step::MoveTo { at: far, flag: 0 }, wait(m)], true);
    go(&mut sim, &mut squad, 3.0);
    assert!(!gone_on(&sim, &squad), "the player is not there yet: {:?}", waits(&squad));
    squad.set_plan(0, &[Step::MoveTo { at: start, flag: 0 }, wait(m)], true);
    go(&mut sim, &mut squad, 10.0);
    assert!(gone_on(&sim, &squad), "{:?}", waits(&squad));
    assert!(over(&squad, 0).is_some(), "the player's team's wait is over in the same way: {:?}", waits(&squad));
}

#[test]
fn a_watched_mission_meets_as_a_played_one() {
    let m = meet(1, 0);
    let (mut sim, mut squad) = two_teams(1, 1, (-300.0, -200.0), &[wait(m), mv(-300.0, 100.0)]);
    squad.set_plan(0, &[mv(300.0, 250.0), mv(-100.0, 250.0), wait(m), mv(300.0, 0.0)], false);
    assert!(squad.observe(&mut sim, HUMAN).is_some());
    go(&mut sim, &mut squad, 20.0);
    let (a, b) = (over(&squad, 0).expect("team 0"), over(&squad, 1).expect("team 1"));
    assert_eq!(a.0, b.0, "{:?}", waits(&squad));
}

/// Team 1 alone at a cover post with `code`, then a move
fn posted(code: i32, mode: Option<RoeMode>) -> (Sim, Squad) {
    let cover = Step::Cover { at: [-300.0, 0.0, -100.0], watch: [-300.0, 0.0, 300.0], code };
    let mut steps: Vec<Step> = mode.map(Step::Mode).into_iter().collect();
    steps.extend([cover, mv(-300.0, 300.0)]);
    two_teams(0, 2, (-300.0, -200.0), &steps)
}

fn post_over_at(squad: &Squad) -> Option<f32> {
    over(squad, 1).map(|o| o.0)
}

#[test]
fn a_timed_post_is_held_for_its_time_from_when_the_men_are_in_place() {
    let (mut sim, mut squad) = posted(Hold::Time(6).code(), None);
    go(&mut sim, &mut squad, 1.0);
    let line = squad.others[0].line(&sim, None);
    assert_eq!(line.hold.as_deref(), Some("COVERING-6"), "not in place yet: {line:?}");
    go(&mut sim, &mut squad, 25.0);
    let begun = waits(&squad).into_iter().find(|w| w.2 == "begun").expect("begun");
    assert_eq!(begun.3, "6 s");
    let end = post_over_at(&squad).expect("over");
    assert!(end - begun.0 >= 6.0, "{} to {end}", begun.0);
    assert!(end - begun.0 < 6.0 + 16.0, "{} to {end}", begun.0);
    assert!(flat(lead(&sim, &squad.others[0]), [-300.0, 0.0, 300.0]) < 130.0, "{:?}", told(&squad));
}

#[test]
fn a_timed_post_does_not_end_while_an_enemy_is_in_sight() {
    let (mut sim, mut squad) = posted(Hold::Time(3).code(), Some(RoeMode::Recon));
    sim.npcs.push(blind_terrorist_at([-300.0, 0.0, 250.0]));
    go(&mut sim, &mut squad, 25.0);
    assert_eq!(post_over_at(&squad), None, "{:?}", waits(&squad));
    assert_eq!(squad.others[0].line(&sim, None).hold.as_deref(), Some("COVERING-0"));
    sim.npcs.clear();
    let gone = sim.time;
    go(&mut sim, &mut squad, 2.0);
    assert!(post_over_at(&squad).is_some_and(|t| t - gone < 0.5), "as soon as none is in sight: {:?}", waits(&squad));
}

#[test]
fn a_quiet_post_ends_after_so_long_with_no_one_seen() {
    let (mut sim, mut squad) = posted(Hold::Quiet(4).code(), Some(RoeMode::Recon));
    sim.npcs.push(blind_terrorist_at([-300.0, 0.0, 250.0]));
    go(&mut sim, &mut squad, 20.0);
    assert_eq!(post_over_at(&squad), None, "{:?}", waits(&squad));
    assert_eq!(squad.others[0].line(&sim, None).hold.as_deref(), Some("COVERING-QUIET"));
    sim.npcs.clear();
    let gone = sim.time;
    go(&mut sim, &mut squad, 8.0);
    let end = post_over_at(&squad).expect("over");
    assert!(end - gone >= 3.9 && end - gone < 5.0, "{gone} to {end}");
    assert!(over(&squad, 1).is_some_and(|o| o.1 == "quiet for 4 s"));
}

#[test]
fn the_players_own_post_holds_its_time_and_an_observed_teams_too() {
    let (mut sim, mut squad) = room(1);
    let at = sim.players[HUMAN].player.pos;
    squad.set_plan(0, &[Step::Defend { at, code: Hold::Time(3).code() }, mv(300.0, 300.0)], true);
    go(&mut sim, &mut squad, 1.0);
    assert!(squad.team.queue.iter().any(|q| matches!(q.step, Step::Defend { .. })), "still held");
    go(&mut sim, &mut squad, 25.0);
    assert!(!squad.team.queue.iter().any(|q| matches!(q.step, Step::Defend { .. })), "passed once the time is over: {:?}", waits(&squad));
    assert!(over(&squad, 0).is_some_and(|o| o.1 == "3 s over"), "{:?}", waits(&squad));
}

#[test]
fn the_log_says_what_the_orders_file_holds_that_is_not_played_once() {
    let (mut sim, mut squad) = room(0);
    squad.team.waits.notes = vec!["orders not played in a mission: 2".into()];
    go(&mut sim, &mut squad, 1.0);
    assert_eq!(detail_of(&squad, "orders"), ["orders not played in a mission: 2"]);
}
