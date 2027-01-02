use std::rc::Rc;

use super::*;
use crate::collision::CollisionWorld;
use crate::collision::Params;
use crate::mission::{Alertness, Drive, Plan, Stance, Step, Vehicle};
use crate::objectives::{Outcome, VicCond};
use crate::sim::aim::MP5K;
use crate::sim::characters::Npc;
use crate::mission::Kind as MissionKind;
use crate::sim::rules::{MissionRules, Role};
use crate::sim::terrorist::{Mind, Orders};
use crate::sim::{Config, Input, TICK};
use crate::vehicle::Seat;

mod damage;

/// A car 200 wide and 600 long, two seats, facing +z at the origin
pub(in crate::sim) fn def(steps: Vec<CarStep>, passengers: &[&str]) -> Def {
    let drive = Drive {
        car: true,
        avoids_humans: false,
        file: "test.vcl".into(),
        passengers: passengers.iter().map(|p| p.to_string()).collect(),
        delay: 0.0,
        at: [0.0; 3],
        heading: 0,
        steps,
    };
    let seats = vec![
        Seat { exit: [-160.0, 0.0, 100.0], at: [-50.0, 80.0, 150.0] },
        Seat { exit: [160.0, 0.0, 100.0], at: [50.0, 80.0, 150.0] },
    ];
    Def {
        record: Vehicle { name: "Bus".into(), icon_shown: false, primary: false, path: Vec::new(), drive },
        spec: Spec { cruise: 300.0, under_attack: 600.0, acceleration: 100.0, deceleration: 200.0, activation: 100.0, armor: 800.0, seats, ..Spec::default() },
        hull: Hull::of_box([-100.0, 0.0, -300.0], [100.0, 250.0, 300.0]),
        panes: Vec::new(),
        wheels: Vec::new(),
        wreck: None,
    }
}

fn man(name: &str, at: V3) -> Npc {
    Npc { name: name.into(), pos: at, floor: at[1], stance: Some(Stance::Stand), mind: Some(Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3)), ..Npc::default() }
}

/// A flat floor, the men `npcs`, and a player far off
fn yard(npcs: Vec<Npc>) -> Sim {
    stage(npcs, CollisionWorld::flat_floor(0.0, 20000.0))
}

fn stage(npcs: Vec<Npc>, world: CollisionWorld) -> Sim {
    let level = Rc::new(crate::demo::map());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, npcs);
    sim.add_player([-3000.0, 0.0, -3000.0]);
    sim.vehicle_rule = true;
    sim
}

fn run(sim: &mut Sim, seconds: f32) -> Vec<Event> {
    let mut out = Vec::new();
    for _ in 0..(seconds / TICK).round() as usize {
        out.extend(sim.tick(&[Input::default()], TICK));
    }
    out
}

fn logged(events: &[Event], what: &str) -> bool {
    events.iter().any(|e| matches!(e, Event::Log(l) if l.contains(what)))
}

fn fall(sim: &mut Sim, n: usize) {
    let (now, posture) = (sim.time, sim.npcs[n].posture());
    sim.npcs[n].health.apply_blast(1000.0, combat::Facing::Front, now, posture);
}

/// The driver by the first seat's exit, and the car with `steps`
fn manned(steps: Vec<CarStep>) -> Sim {
    let mut sim = yard(vec![man("N", [-190.0, 0.0, 100.0])]);
    sim.add_vehicle(def(steps, &["N"]));
    sim
}

fn straight(to: f32) -> Vec<CarStep> {
    vec![CarStep::PatrolPath(vec![[0.0, 0.0, 0.0], [0.0, 0.0, to]])]
}

fn at_speed(speed: f32) -> Vec<CarStep> {
    let mut steps = vec![CarStep::ChangeSpeed(speed)];
    steps.extend(straight(20000.0));
    steps
}

#[test]
fn a_passenger_within_the_activation_distance_of_an_exit_boards_and_drives() {
    let mut sim = manned(straight(5000.0));
    let ev = run(&mut sim, 0.02);
    assert_eq!(sim.cars[0].seats, [Some(0), None]);
    assert_eq!(sim.cars[0].state, State::Driving);
    assert!(logged(&ev, "boarded") && logged(&ev, "started"));
    let n = &sim.npcs[0];
    let seat = sim.cars[0].pose.world([-50.0, 80.0, 150.0]);
    assert!(n.seated && (n.pos[0] - seat[0]).abs() < 0.01 && (n.floor - 80.0).abs() < 0.01, "{:?} {}", n.pos, n.floor);
}

#[test]
fn a_man_too_far_from_every_exit_does_not_board() {
    let mut sim = yard(vec![man("N", [-270.0, 0.0, 100.0])]);
    sim.add_vehicle(def(straight(5000.0), &["N"]));
    run(&mut sim, 1.0);
    assert_eq!((sim.cars[0].seats[0], sim.cars[0].state, sim.cars[0].pose.at), (None, State::Boarding, [0.0; 3]));
}

#[test]
fn it_waits_for_every_passenger_still_up() {
    let mut sim = yard(vec![man("A", [-190.0, 0.0, 100.0]), man("B", [-900.0, 0.0, 100.0])]);
    sim.add_vehicle(def(straight(5000.0), &["A", "B"]));
    run(&mut sim, 1.0);
    assert_eq!(sim.cars[0].state, State::Boarding);
    // The second falls: no one else is waited for
    fall(&mut sim, 1);
    run(&mut sim, 0.2);
    assert_eq!(sim.cars[0].state, State::Driving);
}

#[test]
fn a_time_delay_is_waited_in_seconds() {
    let mut sim = yard(vec![man("N", [-190.0, 0.0, 100.0])]);
    let mut d = def(straight(5000.0), &["N"]);
    d.record.drive.delay = 3.0;
    sim.add_vehicle(d);
    run(&mut sim, 2.5);
    assert_eq!(sim.cars[0].state, State::Boarding);
    run(&mut sim, 1.0);
    assert_eq!(sim.cars[0].state, State::Driving);
}

#[test]
fn it_speeds_up_by_its_acceleration_to_the_plans_speed() {
    let mut sim = manned(at_speed(150.0));
    run(&mut sim, 1.0);
    let car = &sim.cars[0];
    assert!((car.speed - 100.0).abs() < 4.0, "{}", car.speed);
    assert!((car.pose.at[2] - 50.0).abs() < 4.0, "{:?}", car.pose.at);
    assert!(car.wheel > 0.0);
    run(&mut sim, 2.0);
    assert_eq!(sim.cars[0].speed, 150.0);
}

#[test]
fn at_its_routes_end_it_stops_for_good_and_its_driver_gets_out() {
    let mut sim = manned(straight(600.0));
    let route = Plan { route: vec![Step::Guard(1.0), Step::Move([3000.0, 0.0, 0.0])], ..Plan::default() };
    let mind = sim.npcs[0].mind.take().unwrap().with_orders(0, Rc::new(Orders { plan: route, ..Orders::default() }));
    sim.npcs[0].mind = Some(mind);
    let ev = run(&mut sim, 12.0);
    let car = &sim.cars[0];
    assert_eq!((car.state, car.speed, car.seats[0]), (State::Stopped(Why::RouteOver), 0.0, None));
    assert!(logged(&ev, "passenger_out"));
    let n = &sim.npcs[0];
    let exit = car.pose.world([-160.0, 0.0, 100.0]);
    assert!(!n.seated && (n.pos[0] - exit[0]).abs() < 1.0 && (n.pos[2] - exit[2]).abs() < 1.0 && n.floor == 0.0, "{:?} {exit:?}", n.pos);
    assert!(n.mind.as_ref().unwrap().plan().route.is_empty(), "the leader's plan is over");
    let at = car.pose.at;
    run(&mut sim, 2.0);
    assert_eq!(sim.cars[0].pose.at, at);
}

#[test]
fn it_turns_ten_degrees_at_most_in_one_think() {
    let mut sim = manned(vec![CarStep::PatrolPath(vec![[1000.0, 0.0, 0.0]])]);
    run(&mut sim, TICK);
    let yaw = sim.cars[0].pose.yaw.to_degrees();
    assert!((yaw - 10.0).abs() < 0.01, "{yaw}");
    run(&mut sim, 1.0);
    assert!(sim.cars[0].pose.yaw.to_degrees() > 45.0);
}

#[test]
fn a_dead_driver_brakes_it_at_half_the_deceleration_and_stays_in_his_seat() {
    let mut sim = manned(at_speed(300.0));
    run(&mut sim, 4.0);
    assert_eq!(sim.cars[0].speed, 300.0);
    fall(&mut sim, 0);
    let ev = run(&mut sim, 1.0);
    assert!(logged(&ev, "braking (driver_down)"));
    let speed = sim.cars[0].speed;
    assert!((speed - 210.0).abs() < 15.0, "half of 200 a second: {speed}");
    let ev = run(&mut sim, 3.0);
    assert!(logged(&ev, "stopped (driver_down)"));
    assert_eq!((sim.cars[0].state, sim.cars[0].seats[0]), (State::Stopped(Why::DriverDown), Some(0)));
    assert!(sim.npcs[0].seated && sim.npcs[0].floor == 80.0);
}

#[test]
fn a_man_ahead_is_pushed_and_run_over_above_600_and_one_beside_it_is_left_alone() {
    for (speed, dies) in [(300.0, false), (600.0, true), (700.0, true)] {
        let mut sim = yard(vec![man("N", [-190.0, 0.0, 100.0]), man("Ahead", [0.0, 0.0, 2800.0]), man("Beside", [125.0, 0.0, 800.0])]);
        sim.add_vehicle(def(at_speed(speed), &["N"]));
        run(&mut sim, 12.0);
        assert_eq!(sim.npcs[1].health.is_dead(), dies, "at {speed}");
        // A man killed lies where he was struck
        assert!(sim.npcs[1].pos[2] > if dies { 2800.0 } else { 2900.0 }, "pushed at {speed}: {:?}", sim.npcs[1].pos);
        assert!(!sim.npcs[2].health.is_dead());
        assert!((sim.npcs[2].pos[0] - 125.0).abs() < 1.0 && (sim.npcs[2].pos[2] - 800.0).abs() < 1.0, "{:?}", sim.npcs[2].pos);
    }
}

#[test]
fn a_terrorist_run_over_is_not_the_teams_kill() {
    let by_team = "TERRORIST_CASUALTY_COUNT\nDESCRIPTION T\nTHRESHOLD ANY\nKILLED_BY_TEAM 1\nRESULT FAILURE\n";
    for (verdicts, lost) in [(true, false), (false, true)] {
        let mut sim = yard(vec![man("N", [-190.0, 0.0, 100.0]), man("Ahead", [0.0, 0.0, 2800.0])]);
        sim.add_vehicle(def(at_speed(700.0), &["N"]));
        (sim.god, sim.respawn, sim.mission_verdicts) = (true, false, verdicts);
        sim.start_rules(MissionRules::new(MissionKind::Recon, VicCond::parse(by_team), vec![Role::Terrorist, Role::Terrorist], None));
        run(&mut sim, 12.0);
        assert!(sim.npcs[1].health.is_dead());
        assert_eq!(matches!(outcome(&sim), Outcome::Failed(Some(_))), lost, "verdicts {verdicts}");
    }
}

#[test]
fn the_players_man_is_run_over_as_any_other() {
    let mut sim = manned(at_speed(700.0));
    sim.respawn = false;
    sim.players[0].player.pos = [0.0, 0.0, 2800.0];
    run(&mut sim, 12.0);
    assert!(sim.players[0].respawn_at.is_some() || sim.players[0].hp <= 0.0, "{}", sim.players[0].hp);
}

#[test]
fn with_the_avoid_flag_it_waits_for_a_man_ahead_without_turning_and_drives_on() {
    let mut sim = yard(vec![man("N", [-260.0, 0.0, 100.0]), man("Ahead", [20.0, 0.0, 340.0])]);
    let mut d = def(vec![CarStep::PatrolPath(vec![[0.0, 0.0, 4000.0]])], &["N"]);
    d.record.drive.avoids_humans = true;
    d.hull = Hull::of_box([-200.0, 0.0, -300.0], [200.0, 250.0, 300.0]);
    d.spec.seats[0].exit = [-250.0, 0.0, 100.0];
    sim.add_vehicle(d);
    run(&mut sim, 2.0);
    let car = &sim.cars[0];
    assert!(car.waiting && car.seats[0].is_some(), "{car:?}");
    assert_eq!((car.pose.at, car.pose.yaw, car.speed), ([0.0; 3], 0.0, 0.0));
    sim.npcs[1].pos = [2000.0, 0.0, 0.0];
    run(&mut sim, 2.0);
    assert!(!sim.cars[0].waiting && sim.cars[0].pose.at[2] > 50.0);
}

#[test]
fn another_vehicle_in_the_way_holds_it_where_it_was() {
    let mut sim = manned(straight(5000.0));
    let mut parked = def(Vec::new(), &[]);
    parked.record.drive.at = [0.0, 0.0, 800.0];
    sim.add_vehicle(parked);
    run(&mut sim, 8.0);
    let z = sim.cars[0].pose.at[2];
    assert!(z > 150.0 && z <= 200.0, "{z}");
}

#[test]
fn a_wall_holds_it_where_it_was() {
    let mut sim = manned(straight(5000.0));
    sim.world.add_wall(800.0, 300.0, 1000.0);
    run(&mut sim, 8.0);
    // Its probe is half its length less half its width ahead, its sweep half its width round
    let z = sim.cars[0].pose.at[2];
    assert!(z > 450.0 && z <= 500.0, "{z}");
}

fn walker(at: V3, route: Vec<Step>) -> Sim {
    // The demo room, which has the ways a man walks by
    let world = CollisionWorld::from_map(&crate::demo::map(), Params::default());
    let mut sim = stage(vec![man("Walker", at)], world);
    sim.add_vehicle(def(Vec::new(), &[]));
    let mind = sim.npcs[0].mind.take().unwrap().with_orders(0, Rc::new(Orders { plan: Plan { route, ..Plan::default() }, ..Orders::default() }));
    sim.npcs[0].mind = Some(mind);
    sim
}

#[test]
fn a_man_walking_into_it_goes_round_by_its_corners() {
    // His first point is inside the box and is dropped; the second is across it
    let mut sim = walker([-400.0, 0.0, 0.0], vec![Step::Move([0.0, 0.0, 0.0]), Step::Move([400.0, 0.0, 0.0]), Step::Guard(10000.0)]);
    let mut widest: f32 = 0.0;
    for _ in 0..(25.0 / TICK) as usize {
        sim.tick(&[Input::default()], TICK);
        let p = sim.npcs[0].pos;
        assert!(!(p[0].abs() < 130.0 && p[2].abs() < 330.0), "walked into it at {p:?}");
        widest = widest.max(p[2].abs());
    }
    assert!(sim.npcs[0].pos[0] > 340.0 && widest > 360.0, "{:?} {widest}", sim.npcs[0].pos);
}

#[test]
fn the_player_cannot_walk_into_it() {
    let mut sim = yard(Vec::new());
    sim.add_vehicle(def(Vec::new(), &[]));
    sim.players[0].player.pos = [-400.0, 0.0, 0.0];
    let mut input = Input { forward: true, run: true, ..Input::default() };
    input.set_look(crate::net::bot::yaw_of([1.0, 0.0, 0.0]), 0.0);
    for _ in 0..(3.0 / TICK) as usize {
        sim.tick(&[input], TICK);
    }
    let x = sim.players[0].player.pos[0];
    assert!(x > -160.0 && x <= -100.0, "{x}");
}

const WIN_AND_LOSE: &str = "SPECIFIC_HUMAN_CONDITION\nDESCRIPTION K\nACTOR N\nHAS_BEEN_KILLED 1\nGOAL_TYPE PRIMARY_GOAL\nRESULT PARTIAL_SUCCESS\n\n\
ACTOR_LOCATION_CONDITION\nDESCRIPTION E\nRESULT FAILURE\nGOAL_TYPE NOT_GOAL\nACTOR \"Bus\"\nLOCATION 0 0 1500\nDISTANCE 200\nFAILS_CONDITION 1 0\n";

fn mission(sim: &mut Sim) {
    sim.god = true;
    sim.respawn = false;
    sim.start_rules(MissionRules::new(MissionKind::Classic, VicCond::parse(WIN_AND_LOSE), vec![Role::Terrorist], None));
}

fn outcome(sim: &Sim) -> Outcome {
    sim.rules.as_ref().unwrap().tracker.outcome.clone()
}

#[test]
fn the_bus_reaching_the_point_fails_the_mission() {
    let mut sim = manned(straight(3000.0));
    mission(&mut sim);
    run(&mut sim, 4.0);
    assert_eq!(outcome(&sim), Outcome::Going);
    run(&mut sim, 8.0);
    assert!(matches!(outcome(&sim), Outcome::Failed(_)), "{:?} {:?}", outcome(&sim), sim.cars[0].pose.at);
}

/// The driver seated, the mission's rules watching, the game's gunfire chart in force. None without
/// the chart.
fn seated(armor: f32) -> Option<Sim> {
    let gunfire = crate::gfcm::read(std::path::Path::new("data/kit/gfcm.txt")).ok()?;
    let mut sim = manned(straight(3000.0));
    mission(&mut sim);
    sim.gunfire = Some(gunfire);
    let mut d = (*sim.cars[0].def).clone();
    d.spec.armor = armor;
    sim.cars[0].def = Rc::new(d);
    run(&mut sim, TICK);
    Some(sim)
}

#[test]
fn a_bullet_goes_through_the_body_only_with_energy_to_spare() {
    for (armor, through) in [(1.0, true), (1.0e7, false)] {
        let Some(sim) = seated(armor) else { return };
        let car = &sim.cars[0];
        // Level with the seat, from outside the car's left side
        let from = car.pose.world([-600.0, 150.0, 150.0]);
        let dir = car.pose.turn([1.0, 0.0, 0.0]);
        let (i, d, pane) = sim.vehicle_hit(from, dir, &[]).expect("the side is struck");
        assert_eq!((i, pane), (0, None));
        assert!((d - 500.0).abs() < 1.0, "{d}");
        assert!(sim.vehicle_hit(from, dir, &[(0, None)]).is_none());
        let left = sim.pierce_vehicle(0, Some(&("9mmP(FMJ)".to_string(), false)), None, d);
        assert_eq!(left.is_some(), through, "armor {armor}: {left:?}");
    }
}

#[test]
fn a_face_turned_away_or_of_gunpass_texture_stops_no_bullet() {
    let face = Face { v: [[0.0, 0.0, 0.0], [0.0, 100.0, 0.0], [0.0, 0.0, 100.0]], normal: [-1.0, 0.0, 0.0], passes: false, explodes: false };
    let from = [-100.0, 20.0, 20.0];
    assert_eq!(face.hit(from, [1.0, 0.0, 0.0]), Some(100.0));
    assert_eq!(Face { normal: [1.0, 0.0, 0.0], ..face }.hit(from, [1.0, 0.0, 0.0]), None);
    assert_eq!(Face { passes: true, ..face }.hit(from, [1.0, 0.0, 0.0]), None);
}

#[test]
fn a_new_round_puts_it_back() {
    let mut sim = manned(straight(5000.0));
    sim.mark_start();
    run(&mut sim, 3.0);
    assert!(sim.cars[0].pose.at[2] > 100.0);
    sim.new_round(3);
    let car = &sim.cars[0];
    assert_eq!((car.pose.at, car.state, car.seats[0], car.speed), ([0.0; 3], State::Boarding, None, 0.0));
    assert!(!sim.npcs[0].seated);
}

#[test]
fn a_dump_says_where_each_vehicle_is_and_what_it_does() {
    let mut sim = manned(straight(3000.0));
    run(&mut sim, TICK);
    assert_eq!(sim.vehicle_report(), ["Bus: at (0, 0, 0) heading 0, speed 2, driving, step 0, seats n0 -"]);
}

#[test]
fn a_man_pushed_is_said_once_by_each_vehicle() {
    let mut sim = yard(vec![man("N", [-190.0, 0.0, 100.0]), man("Ahead", [0.0, 0.0, 800.0])]);
    sim.add_vehicle(def(at_speed(300.0), &["N"]));
    let ev = run(&mut sim, 8.0);
    let said = ev.iter().filter(|e| matches!(e, Event::Log(l) if l.contains("man_pushed character 1"))).count();
    assert_eq!(said, 1);
}

#[test]
fn its_own_passenger_on_foot_is_not_pushed() {
    let mut sim = yard(vec![man("N", [-190.0, 0.0, 100.0]), man("Own", [0.0, 0.0, 800.0])]);
    sim.add_vehicle(def(at_speed(300.0), &["N"]));
    run(&mut sim, 1.0);
    sim.cars[0].passengers.push(1);
    let ev = run(&mut sim, 7.0);
    assert!(!logged(&ev, "man_pushed character 1"));
    // Where he stands is his own brain's: a push would have carried him along its way
    assert!(sim.npcs[1].pos[2] < 900.0, "{:?}", sim.npcs[1].pos);
    assert!(sim.cars[0].pose.at[2] > 1500.0, "{:?}", sim.cars[0].pose.at);
}

/// A round from the car's left at its driver's seat: where it ended. None without the gunfire chart.
fn round_at_the_side(armor: f32, pane: bool) -> Option<(Sim, V3)> {
    let gunfire = crate::gfcm::read(std::path::Path::new("data/kit/gfcm.txt")).ok()?;
    let mut sim = yard(Vec::new());
    let mut d = def(Vec::new(), &[]);
    d.spec.armor = armor;
    if pane {
        d.panes = vec![(Kind::Standard, Hull::of_box([-103.0, 100.0, 100.0], [-102.0, 200.0, 200.0]))];
    }
    sim.add_vehicle(d);
    sim.gunfire = Some(gunfire);
    sim.pane_bullets = true;
    sim.shot_through_glass = true;
    let mut ev = Vec::new();
    sim.bullet([-600.0, 150.0, 150.0], [1.0, 0.0, 0.0], crate::sim::Shooter::Player(0), &mut ev);
    let end = ev.iter().find_map(|e| match e {
        Event::Shot { end, .. } => Some(*end),
        _ => None,
    })?;
    Some((sim, end))
}

#[test]
fn a_round_fired_in_play_stops_at_a_face_it_cannot_pass_and_goes_on_through_one_it_can() {
    let Some((_, end)) = round_at_the_side(1.0e7, false) else { return };
    assert!((end[0] + 100.0).abs() < 1.0, "{end:?}");
    let Some((_, end)) = round_at_the_side(1.0, false) else { return };
    assert!(end[0] > 100.0, "{end:?}");
}

#[test]
fn a_round_fired_in_play_breaks_a_vehicles_pane_and_flies_on() {
    let Some((sim, end)) = round_at_the_side(1.0, true) else { return };
    assert!(sim.cars[0].broken[0]);
    assert!(end[0] > 100.0, "{end:?}");
}

#[test]
fn a_client_sees_the_vehicle_and_who_sits_in_it_as_the_server_has_them() {
    let mut server = manned(straight(3000.0));
    let mut client = manned(straight(3000.0));
    run(&mut server, 3.0);
    let snap = crate::net::proto::Snapshot::capture(&server, 1, 0, 0);
    snap.apply(&mut client, 0);
    let (s, c) = (&server.cars[0], &client.cars[0]);
    assert_eq!((c.pose, c.speed, c.state, &c.seats), (s.pose, s.speed, s.state, &s.seats));
    assert!(client.npcs[0].seated && client.npcs[0].floor == server.npcs[0].floor);
    assert_eq!(client.world.blockers, server.world.blockers);
}

/// M50's level with its mission as the campaign runs it: the terrorists placed, the bus in play and
/// the mission's conditions watched. None without the game's files (RR_BO_INSTALL, or
/// ~/rr-bo-install, for the campaign's own).
fn bt04() -> Option<Sim> {
    use crate::mission::Difficulty;
    let install = std::env::var_os("RR_BO_INSTALL").map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join("rr-bo-install")))?;
    let missions = install.join("mods/Rainbow Six/mission");
    let mission = missions.join("BT04_misMed.mdf");
    let map = "data/map/bt04/bt04.map";
    let Ok(conditions) = std::fs::read(missions.join("VicCond_BT04_mis.txt")) else {
        eprintln!("SKIPPED: no campaign mission (RR_BO_INSTALL)");
        return None;
    };
    crate::util::find_named(std::path::Path::new("data/map/bt04"), "bt04.map")?;
    let setup = crate::net::proto::Setup {
        seats: Vec::new(),
        map: map.to_string(), model: "data/character/team_hrt/blue_M_a.CRP".to_string(), idle: "up_none_cyc".to_string(),
        magazine: 30, ammo: 30, reserve: 900, grenades: 3, speed_scale: 1.0, seed: 99, culling: true, pvp: false,
        friendly_fire: true, respawn: false, climb: false, lean_move: false, smoke_cloud: false, doors_stop_blasts: false, footsteps_heard: true, elite_balance: None, leaf_concealment: false, body_clearance: false, fluid_doors: false, cam3p: false, corpse_settle: false, death_fall_speed: 1.0, modern_handling: false, corpse_clear: false, difficulty: Difficulty::Medium, bases: [Vec::new(), Vec::new()], uniforms: crate::net::proto::UNIFORMS.map(String::from), base_pairs: Vec::new(), doors_open: None, mission: Some(mission.display().to_string()), npcs: Vec::new(),
    };
    let mut sim = crate::net::setup::build_sim(&setup).unwrap();
    sim.add_player([0.0, 0.0, 0.0]);
    sim.god = true;
    let roles = vec![Role::Terrorist; sim.npcs.len()];
    sim.start_rules(MissionRules::new(MissionKind::Classic, VicCond::parse(&String::from_utf8_lossy(&conditions)), roles, None));
    // The driver's team waits for another team's alarm plan to wake it: here it is woken at once
    sim.activate_team("BusDriver", 0);
    Some(sim)
}

/// Runs until `done`, `seconds` at most
fn until(sim: &mut Sim, seconds: f32, done: impl Fn(&Sim) -> bool) -> bool {
    for _ in 0..(seconds / TICK) as usize {
        if done(sim) {
            return true;
        }
        sim.tick(&[Input::default()], TICK);
    }
    done(sim)
}

fn driver(sim: &Sim) -> usize {
    sim.npcs.iter().position(|n| n.name == "N").unwrap()
}

#[test]
fn on_m50_the_driver_boards_the_bus_and_drives_it_off_along_its_path() {
    let Some(mut sim) = bt04() else { return };
    assert_eq!(sim.cars.len(), 1);
    let start = sim.cars[0].pose.at;
    assert!(until(&mut sim, 90.0, |s| s.cars[0].state == State::Driving), "{:?} {:?}", sim.cars[0].seats, sim.npcs[driver(&sim)].pos);
    assert_eq!(sim.cars[0].seats[0], Some(driver(&sim)));
    assert!(until(&mut sim, 30.0, |s| super::super::dist3(s.cars[0].pose.at, start) > 1500.0), "{:?} from {start:?}", sim.cars[0].pose.at);
    eprintln!("M50: the bus left {start:?}, now at {:?} after {:.1}s", sim.cars[0].pose.at, sim.time);
}

#[test]
fn on_m50_the_bus_reaching_its_point_fails_the_mission() {
    let Some(mut sim) = bt04() else { return };
    let ended = until(&mut sim, 240.0, |s| outcome(s) != Outcome::Going);
    assert!(ended && matches!(outcome(&sim), Outcome::Failed(_)), "{:?} {:?} step {}", outcome(&sim), sim.cars[0].pose.at, sim.cars[0].step());
    eprintln!("M50: failed at {:.1}s with the bus at {:?}", sim.time, sim.cars[0].pose.at);
}

#[test]
fn on_m50_a_shot_that_reaches_the_seated_driver_kills_him_stops_the_bus_and_meets_the_goal() {
    let Some(mut sim) = bt04() else { return };
    assert!(until(&mut sim, 90.0, |s| s.cars[0].state == State::Driving));
    until(&mut sim, 2.0, |_| false);
    let n = driver(&sim);
    // The player takes up a rifle of the game's, whose round goes through the bus
    let rifle = std::rc::Rc::new(crate::weapon::read(std::path::Path::new("data/kit/pw_m14.wpn")).unwrap());
    assert_eq!(rifle.ammo.as_deref(), Some("7.62x51mm(FMJ)"));
    sim.players[0].arms.held = vec![crate::sim::arms::Held { ammo: rifle.magazine, reserve: 0, mode: crate::weapon::Mode::Single, spare: 0, left: None, mags: Default::default(), weapon: rifle }];
    // Rounds from ahead of the bus at the driver, on lines that reach him past its faces
    let mut fired = 0;
    for turn in [0.0f32, 0.3, -0.3, 0.6, -0.6, 0.9, -0.9] {
        for height in [70.0, 60.0, 80.0, 50.0, 90.0, 100.0] {
            if sim.npcs[n].health.is_dead() {
                break;
            }
            let car = &sim.cars[0];
            let seat = car.def.spec.seats[0].at;
            let target = car.pose.world([seat[0], seat[1] + height, seat[2]]);
            let from = car.pose.world([seat[0] + 600.0 * turn.sin(), seat[1] + height, seat[2] + 600.0 * turn.cos()]);
            let d = [target[0] - from[0], target[1] - from[1], target[2] - from[2]];
            let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            let dir = d.map(|v| v / len);
            let chars = sim.characters.as_ref().unwrap();
            let Some(body) = chars.raycast(&sim.npcs[n], sim.time, sim.fall_clock(), from, dir) else { continue };
            // A face before him must be one the rifle's round gets through
            let ammo = Some(("7.62x51mm(FMJ)".to_string(), false));
            if sim.vehicle_hit(from, dir, &[]).is_some_and(|h| h.1 < body.distance && h.2.is_none() && sim.pierce_vehicle(0, ammo.as_ref(), None, h.1).is_none()) {
                continue;
            }
            fired += 1;
            sim.players[0].player.pos = [from[0], from[1] - 150.0, from[2]];
            let mut ev = Vec::new();
            sim.bullet(from, dir, crate::sim::Shooter::Player(0), &mut ev);
        }
    }
    assert!(fired > 0, "no line reaches him");
    assert!(sim.npcs[n].health.is_dead(), "{fired} rounds, hp {}", sim.npcs[n].health.hp);
    let speed = sim.cars[0].speed;
    until(&mut sim, 1.0, |_| false);
    assert!(matches!(sim.cars[0].state, State::Braking(Why::DriverDown)), "{:?}", sim.cars[0].state);
    let met = outcome(&sim);
    assert!(met != Outcome::Going && !matches!(met, Outcome::Failed(_)), "{met:?}");
    // The game is over once the goal is met: without its rules the bus is seen to come to rest
    sim.rules = None;
    assert!(until(&mut sim, 30.0, |s| matches!(s.cars[0].state, State::Stopped(Why::DriverDown))), "{:?} from {speed}", sim.cars[0].state);
    assert!(sim.npcs[n].seated);
    eprintln!("M50: {fired} rounds, the bus stopped at {:?}, {met:?}", sim.cars[0].pose.at);
}

/// A wall-less floor with one vehicle's box, 200 wide, 600 long, from `bottom` to `top`
fn boxed(bottom: f32, top: f32) -> CollisionWorld {
    let mut world = CollisionWorld::flat_floor(0.0, 20000.0);
    let footprint = crate::vehicle::Footprint { min: [-100.0, -300.0], max: [100.0, 300.0] };
    world.blockers = vec![crate::collision::Blocker { at: [0.0; 3], yaw: 0.0, footprint, bottom, height: top, man_height: 158.0, gap: 0.5 }];
    world
}

/// Walks a man of radius 36.25 from `from` by `d` in one tick: where he comes to and what he touched
fn stepped(world: &CollisionWorld, from: V3, d: [f32; 2]) -> (V3, Option<usize>) {
    let mut p = crate::collision::Player { on_ground: true, ..crate::collision::Player::new(from) };
    let touched = world.step_body(&mut p, d, TICK, ACTOR_RADIUS);
    (p.pos, touched)
}

#[test]
fn a_man_is_put_his_radius_and_half_a_unit_from_a_side_he_comes_to_and_slides_along_it() {
    let world = boxed(0.0, 250.0);
    let (at, touched) = stepped(&world, [-137.0, 0.0, 0.0], [5.0, 4.0]);
    assert!((at[0] + 100.0 + ACTOR_RADIUS + 0.5).abs() < 0.01 && (at[2] - 4.0).abs() < 0.01, "{at:?}");
    assert_eq!(touched, Some(0));
}

#[test]
fn a_box_over_his_head_or_under_his_feet_does_not_touch_him() {
    for (bottom, top) in [(200.0, 400.0), (-100.0, -10.0)] {
        let (at, touched) = stepped(&boxed(bottom, top), [-137.0, 0.0, 0.0], [5.0, 0.0]);
        assert_eq!((at[0], touched), (-132.0, None), "{bottom} {top}");
    }
}

#[test]
fn a_man_inside_the_box_walks_out() {
    let (at, touched) = stepped(&boxed(0.0, 250.0), [90.0, 0.0, 0.0], [5.0, 0.0]);
    assert_eq!((at[0], touched), (95.0, None));
}

#[test]
fn a_man_whose_slide_would_put_him_in_another_box_stays_where_he_was() {
    let mut world = boxed(0.0, 250.0);
    // A second box facing the first, nearer than a man is wide: put out of one side he is in the other
    let footprint = crate::vehicle::Footprint { min: [-400.0, -300.0], max: [-172.0, 300.0] };
    world.blockers.push(crate::collision::Blocker { at: [0.0; 3], yaw: 0.0, footprint, bottom: 0.0, height: 250.0, man_height: 158.0, gap: 0.5 });
    let from = [-137.0, 0.0, 0.0];
    let (at, _) = stepped(&world, from, [2.0, 5.0]);
    assert_eq!([at[0], at[2]], [from[0], from[2]]);
}

#[test]
fn a_grenade_bounces_off_its_faces_not_off_the_box() {
    let mut sim = yard(Vec::new());
    sim.add_vehicle(def(Vec::new(), &[]));
    let (dist, normal) = sim.vehicle_face_hit([-150.0, 100.0, 0.0], [1.0, 0.0, 0.0], 200.0).expect("the side");
    assert!((dist - 50.0).abs() < 0.01 && normal[0] < -0.99, "{dist} {normal:?}");
    // The same box with no face there lets it by
    let mut bare = def(Vec::new(), &[]);
    bare.hull.faces.clear();
    let mut sim = yard(Vec::new());
    sim.add_vehicle(bare);
    assert!(sim.vehicle_face_hit([-150.0, 100.0, 0.0], [1.0, 0.0, 0.0], 200.0).is_none());
}

#[test]
fn a_grenade_thrown_at_it_comes_back_off_its_side() {
    let mut sim = yard(Vec::new());
    sim.blast_rules = true;
    sim.add_vehicle(def(Vec::new(), &[]));
    let mut g = crate::grenade::Grenade { pos: [-200.0, 150.0, 0.0], vel: [1500.0, 0.0, 0.0], fuse: 10.0, spin: 0.0, at_rest: false };
    let mut flying = Default::default();
    for _ in 0..12 {
        sim.fly_thrown(&mut g, TICK, &mut flying, None, &mut Vec::new());
    }
    assert!(g.pos[0] < -100.0 && g.vel[0] < 0.0, "{:?} {:?}", g.pos, g.vel);
}

#[test]
fn a_grenade_bounces_off_an_unbroken_pane_of_it() {
    let mut d = def(Vec::new(), &[]);
    d.hull.faces.clear();
    d.panes = vec![(crate::glass::Kind::Standard, Hull::of_box([-100.0, 50.0, -50.0], [100.0, 150.0, 50.0]))];
    let mut sim = yard(Vec::new());
    sim.add_vehicle(d);
    assert!(sim.vehicle_face_hit([-150.0, 100.0, 0.0], [1.0, 0.0, 0.0], 200.0).is_some());
    sim.cars[0].broken[0] = true;
    assert!(sim.vehicle_face_hit([-150.0, 100.0, 0.0], [1.0, 0.0, 0.0], 200.0).is_none());
}

#[test]
fn a_man_goes_round_only_once_he_has_touched_it() {
    // Heading for it but not yet at it: his way is as it was
    let mut sim = walker([-400.0, 0.0, 0.0], vec![Step::Move([400.0, 0.0, 0.0]), Step::Guard(10000.0)]);
    let mut first = None;
    for _ in 0..(10.0 / TICK) as usize {
        sim.tick(&[Input::default()], TICK);
        let n = &sim.npcs[0];
        if n.pos[2].abs() > 40.0 {
            first.get_or_insert(n.pos);
        }
    }
    let turned = first.expect("he went round");
    assert!(turned[0] > -100.0 - ACTOR_RADIUS - 12.0, "turned at {turned:?}");
}

#[test]
fn a_vehicle_hides_whoever_is_behind_it() {
    let mut sim = walker([-400.0, 0.0, 400.0], vec![Step::Guard(10000.0)]);
    let (left, right) = ([-400.0, 150.0, 0.0], [400.0, 150.0, 0.0]);
    assert!(!sim.sees_clear(left, right));
    assert!((sim.bot_sight_reach(left, right) - 300.0).abs() < 1.0, "{}", sim.bot_sight_reach(left, right));
    // Past its end, and up to its side
    let (ahead, beside) = ([400.0, 150.0, 350.0], [-120.0, 150.0, 0.0]);
    assert!(sim.sees_clear([-400.0, 150.0, 350.0], ahead));
    assert!(sim.sees_clear(left, beside));
    sim.set_vehicle_rule(false);
    assert!(sim.sees_clear(left, right));
    assert!(sim.bot_sight_reach(left, right) > 799.0);
}

#[test]
fn a_man_seated_in_a_vehicle_is_seen_in_it_but_not_through_another() {
    let mut sim = walker([-160.0, 0.0, 100.0], vec![Step::Guard(10000.0)]);
    let mut other = def(Vec::new(), &[]);
    sim.cars.clear();
    sim.add_vehicle(def(straight(3000.0), &["Walker", "Nobody"]));
    let seat = sim.cars[0].pose.world([-50.0, 80.0, 150.0]);
    sim.npcs[0].pos = seat;
    sim.npcs[0].seated = true;
    sim.cars[0].seats[0] = Some(0);
    let (eye, chest) = ([-400.0, 180.0, 150.0], [seat[0], seat[1] + 100.0, seat[2]]);
    assert!(sim.sees_clear(eye, chest), "in his own");
    assert!((sim.bot_sight_reach(eye, chest) - 350.0).abs() < 1.0);
    other.record.drive.at = [-250.0, 0.0, 150.0];
    other.hull = Hull::of_box([-20.0, 0.0, -100.0], [20.0, 250.0, 100.0]);
    sim.add_vehicle(other);
    assert!(!sim.sees_clear(eye, chest), "behind another");
}

#[test]
fn a_man_goes_round_by_the_other_end_where_a_wall_stands_before_the_near_one() {
    // The car on M11 parked with its nose at a wall, across the first team's way
    let Some(path) = crate::util::find_named(std::path::Path::new("data/map/cl11"), "cl11.map").or_else(|| crate::util::find_named(std::path::Path::new("data/map"), "cl11.map")) else { return };
    let level = crate::map::read(&path).unwrap();
    let sht = crate::sht::read(&path, level.portals.portals.len()).unwrap();
    let footprint = Footprint { min: [-110.0, -275.0], max: [110.0, 275.0] };
    let car = Blocker { at: [30759.0, 32767.0, 33677.0], yaw: 0.0, footprint, bottom: 0.0, height: 200.0, man_height: 170.0, gap: 0.5 };
    let (feet, goal) = ([30900.0, 32767.0, 33803.0], [30565.0, 32767.0, 33886.0]);
    let near = corners_round(&[car], None, 0, feet, goal);
    assert!(near[0][2] > 33967.0, "{near:?}");
    let way = corners_round(&[car], Some(&sht), 0, feet, goal);
    assert_eq!(way.len(), 2, "{way:?}");
    assert!(way.iter().all(|p| p[2] < 33380.0), "{way:?}");
}

#[test]
fn a_man_pushed_against_a_wall_stays_on_his_side_of_it() {
    let mut sim = yard(vec![man("N", [-190.0, 0.0, 100.0]), man("Ahead", [0.0, 0.0, 1000.0])]);
    sim.add_vehicle(def(at_speed(300.0), &["N"]));
    sim.world.add_wall(1100.0, 300.0, 1000.0);
    run(&mut sim, 12.0);
    assert!(sim.npcs[1].pos[2] < 1100.0, "pushed through the wall: {:?}", sim.npcs[1].pos);
}

#[test]
fn a_man_on_a_bridge_over_one_who_sits_in_a_vehicle_is_no_one_seated_in_it() {
    let mut sim = walker([-160.0, 0.0, 100.0], vec![Step::Guard(10000.0)]);
    sim.cars.clear();
    sim.add_vehicle(def(straight(3000.0), &["Walker", "Nobody"]));
    let seat = sim.cars[0].pose.world([-50.0, 80.0, 150.0]);
    sim.npcs[0].pos = seat;
    sim.npcs[0].seated = true;
    sim.cars[0].seats[0] = Some(0);
    // Close by its other side, so that the look up goes through it
    let below = [seat[0] + 165.0, 20.0, seat[2]];
    assert!(sim.vehicle_hides(below, [seat[0], 700.0, seat[2]]).is_some());
    assert!(sim.vehicle_hides(below, [seat[0], seat[1] + 60.0, seat[2]]).is_none(), "he himself is seen in it");
}

#[test]
fn a_leader_out_of_a_stopped_vehicle_looks_for_cover_from_where_he_stands() {
    let mut sim = manned(straight(600.0));
    let mut out = false;
    for _ in 0..(12.0 / TICK) as usize {
        let ev = run(&mut sim, TICK);
        if logged(&ev, "passenger_out") {
            out = true;
            break;
        }
    }
    assert!(out);
    let mind = sim.npcs[0].mind.as_ref().unwrap();
    assert!(mind.plan().route.is_empty());
    assert!(mind.seeks_cover(), "{:?}", mind.heard_steps);
}

#[test]
fn a_snapshot_that_seats_a_man_twice_seats_him_once() {
    let mut server = manned(straight(3000.0));
    let mut client = manned(straight(3000.0));
    run(&mut server, 3.0);
    let mut snaps = server.vehicle_snaps();
    let again = snaps[0].seats[0];
    snaps[0].seats = vec![again; 4];
    client.apply_vehicle_snaps(&snaps);
    assert_eq!(client.cars[0].seats.iter().flatten().count(), 1);
    // A shorter list leaves no one from before
    snaps[0].seats.clear();
    client.apply_vehicle_snaps(&snaps);
    assert_eq!(client.cars[0].seats.iter().flatten().count(), 0);
}

#[test]
fn a_passenger_of_a_team_not_yet_woken_does_not_board() {
    let mut sim = manned(straight(5000.0));
    sim.npcs[0].inactive = true;
    run(&mut sim, 0.5);
    assert_eq!((sim.cars[0].seats[0], sim.npcs[0].seated), (None, false));
    sim.npcs[0].inactive = false;
    run(&mut sim, 0.5);
    assert_eq!(sim.cars[0].seats[0], Some(0));
}

#[test]
fn a_vehicle_begins_again_with_the_tilt_it_stood_with() {
    let mut sim = manned(Vec::new());
    let tilted = Pose { at: [5.0, 6.0, 7.0], yaw: 0.5, up: [0.6, 0.8, 0.0] };
    sim.cars[0].start = tilted;
    assert_eq!(sim.cars[0].reset().pose, tilted);
}

#[test]
fn the_step_after_a_paths_end_comes_in_the_same_think() {
    let mut sim = manned(vec![CarStep::PatrolPath(vec![[0.0, 0.0, 0.0]]), CarStep::ChangeSpeed(450.0), CarStep::PatrolPath(vec![[0.0, 0.0, 9000.0]])]);
    let mut seen = false;
    for _ in 0..(2.0 / TICK) as usize {
        let ev = run(&mut sim, TICK);
        if logged(&ev, "path_end") {
            seen = true;
            assert!(logged(&ev, "change_speed"), "{ev:?}");
        }
    }
    assert!(seen);
}
