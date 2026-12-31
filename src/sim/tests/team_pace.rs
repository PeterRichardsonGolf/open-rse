//! A team keeps the pace of its slowest man (`Sim::team_pace`): operatives, terrorists and a hostage in the file.

use std::rc::Rc;

use super::*;
use crate::collision::{CollisionWorld, Params};
use crate::mission::{Alertness, Kind, Stance, Zone};
use crate::objectives::VicCond;
use crate::sim::rules::{Care, EscortTeam, MissionRules, Role};
use crate::sim::squad::follow;
use crate::sim::terrorist::Mind;

const MEN: usize = 3;

fn npc(name: &str, at: V3) -> characters::Npc {
    characters::Npc { pos: at, floor: at[1], stance: Some(Stance::Stand), name: name.into(), ..Default::default() }
}

/// Three operatives in one team, 100 apart along the box room, two terrorists and a hostage, under the rule. No man is
/// the player's.
fn room() -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let npcs = vec![npc("Tango", [300.0, 0.0, 300.0]), npc("Tango2", [300.0, 0.0, 200.0]), npc("Hostage1", [0.0, 0.0, 100.0])];
    let mut sim = Sim::new(level, world, config, None, npcs);
    for m in 0..MEN {
        sim.add_player([-200.0, 0.0, -100.0 * m as f32]);
    }
    (sim.god, sim.respawn, sim.team_pace) = (true, false, true);
    sim.escort_teams = vec![EscortTeam { number: 1, escort: true, members: (0..MEN).collect() }];
    sim
}

fn forward(run: bool) -> Input {
    Input { forward: true, run, ..Input::default() }
}

fn full(sim: &Sim, slot: usize, run: bool) -> f32 {
    let p = &sim.players[slot];
    movement::loaded_pace(if run { movement::Movement::Run } else { movement::Movement::Walk }, false, None, p.wounds, p.leg_wounds, false)
}

fn caps(sim: &mut Sim, inputs: &[Input]) -> Vec<Option<f32>> {
    sim.team_caps(inputs);
    sim.players.iter().map(|p| p.pace.cap).collect()
}

#[test]
fn every_operative_of_a_team_is_held_to_the_slowest_one_who_walks_and_no_one_without_the_rule() {
    let mut sim = room();
    let slow = full(&sim, 2, false);
    let inputs = [forward(true), forward(true), forward(false)];
    assert_eq!(caps(&mut sim, &inputs), [Some(slow); MEN]);
    sim.team_pace = false;
    assert_eq!(caps(&mut sim, &inputs), [None; MEN]);
    // Standing, side stepping or going both ways he does not count
    sim.team_pace = true;
    for stands in [Input::default(), Input { left: true, ..Input::default() }, Input { back: true, ..forward(false) }] {
        let inputs = [forward(true), forward(true), stands];
        assert_eq!(caps(&mut sim, &inputs)[0], Some(full(&sim, 0, true)));
    }
}

#[test]
fn a_held_runner_goes_the_slowest_pace_over_the_ground_and_is_still_heard_as_a_runner() {
    let mut sim = room();
    let inputs = [forward(true), forward(true), forward(false)];
    for _ in 0..3 {
        sim.tick(&inputs, TICK);
    }
    let slow = full(&sim, 2, false);
    assert!((sim.players[0].moved_speed - slow).abs() < 1.0, "{} {slow}", sim.players[0].moved_speed);
    let p = &sim.players[0];
    assert!(p.running);
    assert_eq!(crate::stp::Pace::of_speed(p.moved_speed / p.walk_share, false), crate::stp::Pace::Run, "its steps are a run's");
}

#[test]
fn the_man_the_player_plays_counts_for_the_pace_and_is_never_held() {
    let mut sim = room();
    sim.pace_played = vec![0];
    let walk = full(&sim, 0, false);
    assert_eq!(caps(&mut sim, &[forward(false), forward(true), forward(true)]), [None, Some(walk), Some(walk)]);
    let run = full(&sim, 0, true);
    assert_eq!(caps(&mut sim, &[forward(true), forward(true), forward(true)]), [None, Some(run), Some(run)]);
    // Stepping aside, it is the speed he has that counts
    sim.players[0].moved_speed = 90.0;
    let inputs = [Input { left: true, ..Input::default() }, forward(true), forward(true)];
    assert_eq!(caps(&mut sim, &inputs), [None, Some(90.0), Some(90.0)]);
}

#[test]
fn a_man_on_a_move_of_his_own_is_not_held() {
    let mut sim = room();
    sim.players[0].pace.free = true;
    let slow = full(&sim, 2, false);
    assert_eq!(caps(&mut sim, &[forward(true), forward(true), forward(false)]), [None, Some(slow), Some(slow)]);
}

#[test]
fn a_follower_far_behind_is_free_and_the_man_behind_him_takes_his_speed() {
    let mut sim = room();
    let inputs = [forward(false), forward(true), forward(true)];
    let walk = full(&sim, 0, false);
    (sim.players[1].pace.follows, sim.players[2].pace.follows) = (true, true);
    // 400 behind is not over it, a unit more is
    sim.players[1].player.pos = [-200.0, 0.0, -follow::RUN_AT];
    sim.players[2].player.pos = [-200.0, 0.0, -follow::RUN_AT - 100.0];
    assert_eq!(caps(&mut sim, &inputs), [Some(walk); MEN]);
    sim.players[1].player.pos[2] -= 1.0;
    sim.players[2].player.pos[2] -= 1.0;
    sim.players[1].moved_speed = 333.0;
    sim.players[1].pace.run = false;
    assert_eq!(caps(&mut sim, &inputs), [Some(walk), None, Some(333.0)]);
    // Who ran the tick before is held up to 600 behind
    sim.players[2].player.pos[2] = sim.players[1].player.pos[2] - 100.0;
    sim.players[1].player.pos = [-200.0, 0.0, -500.0];
    sim.players[2].player.pos = [-200.0, 0.0, -600.0];
    sim.players[1].pace.run = true;
    assert_eq!(caps(&mut sim, &inputs), [Some(walk); MEN]);
}

fn mind(team: usize, member: usize) -> Mind {
    let mut mind = Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3);
    (mind.team, mind.member) = (team, member);
    mind
}

#[test]
fn terrorists_of_a_team_are_held_to_its_slowest_and_another_team_is_not() {
    let mut sim = room();
    sim.npcs[0].mind = Some(mind(0, 0));
    sim.npcs[1].mind = Some(mind(0, 1));
    sim.npcs[0].pace.walk(500.0, true);
    sim.npcs[1].pace.walk(200.0, false);
    sim.team_caps(&[]);
    assert_eq!((sim.npcs[0].pace.cap, sim.npcs[1].pace.cap), (Some(200.0), Some(200.0)));
    assert_eq!(sim.npcs[0].pace.walk(500.0, true), 200.0);
    assert_eq!(sim.npcs[0].pace.share(), 0.4);
    // What he wanted last tick is all that counts
    sim.team_caps(&[]);
    sim.team_caps(&[]);
    assert_eq!(sim.npcs[0].pace.cap, None);
    sim.npcs[1].mind = Some(mind(1, 0));
    sim.npcs[0].pace.walk(500.0, true);
    sim.npcs[1].pace.walk(200.0, false);
    sim.team_caps(&[]);
    assert_eq!(sim.npcs[0].pace.cap, Some(500.0));
}

#[test]
fn a_hostage_in_the_file_holds_the_team_and_is_held_by_it() {
    let mut sim = room();
    let zone = Zone::new([900.0, 0.0, 900.0], [950.0, 0.0, 950.0]);
    sim.start_rules(MissionRules::new(Kind::HostageRescue, VicCond::default(), vec![Role::Terrorist, Role::Terrorist, Role::Hostage], Some(zone)));
    sim.tell_hostage(2, Care::Following(2));
    sim.rules.as_mut().unwrap().hostages[0].joins_team(1);
    sim.npcs[2].pos = [-200.0, 0.0, -250.0];
    sim.npcs[2].pace.walk(150.0, false);
    let inputs = [forward(true), forward(true), forward(true)];
    assert_eq!(caps(&mut sim, &inputs), [Some(150.0); MEN]);
    assert_eq!(sim.npcs[2].pace.cap, Some(150.0));
}

#[test]
fn a_terrorist_held_to_a_walk_goes_its_speed_and_stays_a_runner_played_slower() {
    let mut sim = room();
    sim.escort_teams.clear();
    for (i, gait) in [(0, characters::Gait::Run), (1, characters::Gait::Walk)] {
        let mut m = mind(0, i);
        m.gait = gait;
        m.path = vec![([sim.npcs[i].pos[0] - 500.0, 0.0, sim.npcs[i].pos[2]], None)];
        sim.npcs[i].mind = Some(m);
    }
    for _ in 0..3 {
        sim.tick(&[], TICK);
    }
    let from = sim.npcs[0].pos;
    sim.tick(&[], TICK);
    let went = (sim.npcs[0].pos[0] - from[0]).hypot(sim.npcs[0].pos[2] - from[2]) / TICK;
    assert!((went - crate::sim::terrorist::WALK_SPEED).abs() < 1.0, "{went}");
    assert_eq!(sim.npcs[0].gait, characters::Gait::Run);
    let held = went / sim.npcs[0].pace.share();
    assert!(sim.npcs[0].pace.share() < 1.0 && held > crate::sim::terrorist::WALK_SPEED * 1.5, "{held}");
}

#[test]
fn a_man_far_behind_who_follows_no_one_is_held_all_the_same() {
    let mut sim = room();
    let inputs = [forward(false), forward(true), forward(true)];
    let walk = full(&sim, 0, false);
    sim.players[1].player.pos = [-200.0, 0.0, -follow::RUN_AT - 100.0];
    sim.players[2].player.pos = [-200.0, 0.0, -follow::RUN_AT - 200.0];
    assert_eq!(caps(&mut sim, &inputs), [Some(walk); MEN]);
    // A terrorist on his way to a post handed to him follows no one; one who follows is free
    sim.escort_teams.clear();
    sim.npcs[0].mind = Some(mind(0, 0));
    sim.npcs[1].mind = Some(mind(0, 1));
    sim.npcs[1].pos = [sim.npcs[0].pos[0] + follow::RUN_AT + 100.0, 0.0, sim.npcs[0].pos[2]];
    for (follows, cap) in [(None, Some(200.0)), (Some(0), None)] {
        sim.npcs[1].mind.as_mut().unwrap().following = follows;
        sim.npcs[0].pace.walk(500.0, true);
        sim.npcs[1].pace.walk(200.0, false);
        sim.team_caps(&[]);
        assert_eq!(sim.npcs[1].pace.cap, cap, "{follows:?}");
    }
}

#[test]
fn a_captive_is_measured_from_the_man_it_walks_after_and_the_captors_from_each_other() {
    let mut sim = room();
    sim.escort_teams.clear();
    sim.team_follow = true;
    sim.npcs.push(npc("Tango3", [300.0, 0.0, 100.0]));
    for (i, place) in [(0, 0), (1, 1), (3, 2)] {
        sim.npcs[i].mind = Some(mind(0, place));
    }
    (sim.npcs[1].mind.as_mut().unwrap().following, sim.npcs[3].mind.as_mut().unwrap().following) = (Some(0), Some(1));
    let zone = Zone::new([900.0, 0.0, 900.0], [950.0, 0.0, 950.0]);
    sim.start_rules(MissionRules::new(Kind::HostageRescue, VicCond::default(), vec![Role::Terrorist, Role::Terrorist, Role::Hostage, Role::Terrorist], Some(zone)));
    sim.tell_hostage(2, Care::Taken(0));
    // Three captors, the hostage second in their file, beside the leader and far from the last captor
    sim.npcs[0].pos = [0.0, 0.0, 0.0];
    sim.npcs[2].pos = [-follow::RUN_AT, 0.0, 0.0];
    sim.npcs[1].pos = [100.0, 0.0, 0.0];
    sim.npcs[3].pos = [150.0, 0.0, 0.0];
    for (i, speed) in [(0, 500.0), (1, 500.0), (2, 150.0), (3, 500.0)] {
        sim.npcs[i].pace.walk(speed, false);
    }
    sim.team_caps(&[]);
    assert_eq!([0, 1, 2, 3].map(|i| sim.npcs[i].pace.cap), [Some(150.0); 4]);
}
