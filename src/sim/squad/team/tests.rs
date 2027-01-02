//! Tests of the teams: each kind of plan step on the box room, the orders, the go codes, the
//! rules of engagement, the change of team, and a real plan with a wait in it.

use super::super::tests::{HUMAN, add_door, blind_terrorist_at, level, room, stand, terrorist_at};
use super::*;
use super::super::team::SPOT_ARRIVE;
use crate::equipment::{ChargeKind, GrenadeDef, ItemDef, ItemKind};
use crate::plan::{Grenade, RoeMode, RoeSpeed, Step};
use crate::sim::squad::RainbowAi;
use crate::voice::{self, Line};
use std::path::Path;
use std::rc::Rc;

fn mv(x: f32, z: f32) -> Step {
    Step::MoveTo { at: [x, 0.0, z], flag: 1 }
}

/// The box room with the player and `mates` beside them (team 0, following the player), and a
/// team of `n` more (team 1) at `at` running `steps`
fn two_teams(mates: usize, n: usize, at: (f32, f32), steps: &[Step]) -> (Sim, Squad) {
    let (mut sim, mut squad) = room(mates);
    squad.set_plan(0, &[], true);
    let mut t = squad.sibling();
    let spots: Vec<V3> = (0..n).map(|k| [at.0 + 70.0 * k as f32, 0.0, at.1]).collect();
    assert_eq!(t.raise_team(&mut sim, &spots, 0.0).len(), n);
    t.set_plan(1, steps, false);
    squad.add_team(t);
    (sim, squad)
}

/// Run for `seconds` with the player standing, and what the game said
fn go(sim: &mut Sim, squad: &mut Squad, seconds: f32) -> Vec<Event> {
    let mut out = Vec::new();
    for _ in 0..(seconds / TICK).round() as usize {
        let input = stand(sim);
        out.extend(squad.tick(sim, HUMAN, input));
    }
    out
}

fn lead(sim: &Sim, t: &Squad) -> V3 {
    sim.players[t.members[0].slot].player.pos
}

/// What the telemetry said of the team's steps: (step, what)
fn told(squad: &Squad) -> Vec<(String, &'static str)> {
    squad.events.iter().filter_map(|e| match e {
        AiEvent::Team { step, what, .. } => Some((step.clone(), *what)),
        _ => None,
    }).collect()
}

fn detail_of(squad: &Squad, what: &str) -> Vec<String> {
    squad.events.iter().filter_map(|e| match e {
        AiEvent::Team { what: w, detail, .. } if *w == what => Some(detail.clone()),
        _ => None,
    }).collect()
}

fn carry(sim: &mut Sim, slot: usize, def: GrenadeDef, n: u32) {
    sim.equip(slot, &[(Rc::new(def), n)]);
}

/// A breaching charge, as the kit files give it
fn breaching_charge() -> Rc<ItemDef> {
    Rc::new(ItemDef {
        key: "ST_EQP_BREACHING_CHARGE".into(),
        name: "BreachingCharge".into(),
        type_name: "Remote Charge".into(),
        kind: ItemKind::Charge(ChargeKind::Breaching),
        encumbrance: 30,
        inventory: String::new(),
        icon: String::new(),
        reticle: String::new(),
        model: None,
        explosion: Some("Breaching Charge".into()),
        zooms: Vec::new(),
    })
}

/// Every member of `squad` carries frag grenades, flashbangs and a breaching charge
fn arm_team(sim: &mut Sim, squad: &Squad) {
    for m in &squad.members {
        sim.equip(m.slot, &[(Rc::new(GrenadeDef::frag()), 2), (Rc::new(GrenadeDef::flashbang()), 2)]);
        sim.give_items(m.slot, &[(breaching_charge(), 1)]);
    }
}

#[test]
fn a_move_step_leads_the_team_to_the_point_with_the_rest_in_file_behind() {
    let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -200.0), &[mv(-300.0, 200.0), mv(200.0, 200.0)]);
    go(&mut sim, &mut squad, 20.0);
    let t = &squad.others[0];
    assert!(flat(lead(&sim, t), [200.0, 0.0, 200.0]) < 120.0, "{:?}", lead(&sim, t));
    assert!(t.team.queue.is_empty() && t.team.current().is_none());
    // The others came after it, and are near
    for m in &t.members[1..] {
        assert!(flat(sim.players[m.slot].player.pos, lead(&sim, t)) < 400.0);
    }
    assert_eq!(told(&squad).iter().filter(|(s, w)| s == "MoveTo" && *w == "done").count(), 2);
    assert_eq!(t.line(&sim, None).action, "WAITING");
}

#[test]
fn a_team_that_runs_into_a_vehicle_on_its_way_goes_round_it() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, 0.0), &[mv(300.0, 0.0)]);
    sim.vehicle_rule = true;
    let mut car = crate::sim::vehicle::tests::def(Vec::new(), &[]);
    car.hull = crate::sim::vehicle::Hull::of_box([-50.0, 0.0, -100.0], [50.0, 250.0, 100.0]);
    sim.add_vehicle(car);
    go(&mut sim, &mut squad, 20.0);
    let at = lead(&sim, &squad.others[0]);
    assert!(flat(at, [300.0, 0.0, 0.0]) < 120.0, "{at:?}");
}

#[test]
fn a_team_that_runs_into_a_vehicle_drops_its_points_inside_it() {
    let (mut sim, mut squad) = two_teams(0, 1, (-350.0, 0.0), &[mv(0.0, 0.0), mv(40.0, 40.0), mv(350.0, 0.0)]);
    sim.vehicle_rule = true;
    sim.plan_execution = true;
    let mut car = crate::sim::vehicle::tests::def(Vec::new(), &[]);
    car.hull = crate::sim::vehicle::Hull::of_box([-200.0, 0.0, -100.0], [200.0, 250.0, 100.0]);
    sim.add_vehicle(car);
    go(&mut sim, &mut squad, 12.0);
    let at = lead(&sim, &squad.others[0]);
    assert!(flat(at, [350.0, 0.0, 0.0]) < 120.0, "{at:?}, {:?}", told(&squad));
    assert_eq!(detail_of(&squad, "skipped"), ["in a vehicle"; 2], "{:?}", told(&squad));
}

#[test]
fn a_plan_leader_walks_round_a_vehicle_by_its_corners_as_points_of_his_way() {
    let (mut sim, mut squad) = two_teams(0, 1, (-350.0, 0.0), &[mv(350.0, 0.0)]);
    sim.vehicle_rule = true;
    sim.plan_execution = true;
    let mut car = crate::sim::vehicle::tests::def(Vec::new(), &[]);
    car.hull = crate::sim::vehicle::Hull::of_box([-200.0, 0.0, -100.0], [200.0, 250.0, 100.0]);
    sim.add_vehicle(car);
    go(&mut sim, &mut squad, 2.5);
    let t = &squad.others[0];
    assert!(t.team.cur.as_ref().is_some_and(|r| !r.round.is_empty()), "the corners are not points of his way: {:?}", lead(&sim, t));
    assert!(t.members[0].round.is_empty());
    go(&mut sim, &mut squad, 12.0);
    let at = lead(&sim, &squad.others[0]);
    assert!(flat(at, [350.0, 0.0, 0.0]) < 120.0, "{at:?}");
}

#[test]
fn a_move_point_passed_with_a_clear_route_ahead_is_not_revisited() {
    let steps = [mv(0.0, 0.0), mv(300.0, 0.0)];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, 0.0), &steps);
    go(&mut sim, &mut squad, 0.1);
    let slot = squad.others[0].members[0].slot;
    sim.players[slot].player.pos = [100.0, 0.0, 0.0];
    go(&mut sim, &mut squad, 0.1);
    let team = &squad.others[0].team;
    assert_eq!(team.plan_index(), 1, "the passed first point stayed current");
    assert_eq!(team.current(), Some(&steps[1]));
}

#[test]
fn a_plan_team_presses_use_and_climbs_a_ledge_on_its_route() {
    crate::ledge::TEST_TRAVEL.with(|t| t.set(Some(crate::ledge::Travel { frames: 76.0, forward: 1.07, up: 1.157 })));
    let step = Step::MoveTo { at: [0.0, 90.0, 100.0], flag: 1 };
    let (mut sim, mut squad) = two_teams(0, 1, (0.0, -300.0), std::slice::from_ref(&step));
    sim.ledge_climb = true;
    sim.ledge_measure = true;
    sim.world.add_ledge(-100.0, 90.0, 200.0, 300.0);
    squad.others[0].nav = None;
    for member in &mut squad.others[0].members { member.nav = None; }
    let slot = squad.others[0].members[0].slot;
    go(&mut sim, &mut squad, 16.0);
    assert!(sim.players[slot].player.pos[1] > 80.0, "the teammate stayed below the ledge: {:?}, events {:?}", sim.players[slot].player.pos, told(&squad));
    assert!(squad.others[0].team.current().is_none(), "the ledge route did not finish");
    assert!(!detail_of(&squad, "skipped").iter().any(|d| d.contains("no headway")));
}

#[test]
fn an_elite_plan_team_presses_use_and_climbs_a_ledge_on_its_route() {
    crate::ledge::TEST_TRAVEL.with(|t| t.set(Some(crate::ledge::Travel { frames: 76.0, forward: 1.07, up: 1.157 })));
    let step = Step::MoveTo { at: [0.0, 90.0, 100.0], flag: 1 };
    let (mut sim, mut squad) = two_teams(0, 1, (0.0, -300.0), std::slice::from_ref(&step));
    squad.set_ai(crate::sim::squad::RainbowAi::Elite, 7);
    sim.ledge_climb = true;
    sim.ledge_measure = true;
    sim.world.add_ledge(-100.0, 90.0, 200.0, 300.0);
    squad.others[0].nav = None;
    for member in &mut squad.others[0].members { member.nav = None; }
    let slot = squad.others[0].members[0].slot;
    go(&mut sim, &mut squad, 16.0);
    assert!(sim.players[slot].player.pos[1] > 80.0, "the elite teammate stayed below the ledge: {:?}, events {:?}", sim.players[slot].player.pos, told(&squad));
    assert!(squad.others[0].team.current().is_none(), "the ledge route did not finish");
}

#[test]
fn a_leader_on_his_plan_and_the_man_behind_move_as_the_teams_mode_and_speed_say() {
    use RoeMode::{Engage, Escort, Recon, SilentEngage};
    use RoeSpeed::{Blitz, Cautious, Normal};
    // (mode, speed, runs, crouches)
    let cells = [
        (Engage, Cautious, false, false),
        (Engage, Normal, false, false),
        (Engage, Blitz, true, false),
        (SilentEngage, Cautious, false, true),
        (SilentEngage, Normal, false, false),
        (SilentEngage, Blitz, true, false),
        (Recon, Cautious, true, true),
        (Recon, Normal, true, true),
        (Recon, Blitz, true, false),
        (Escort, Cautious, false, false),
        (Escort, Normal, false, false),
        (Escort, Blitz, true, false),
    ];
    for elite in [false, true] {
        for (mode, speed, runs, crouches) in cells {
            let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[Step::Mode(mode), Step::Speed(speed), mv(-300.0, 300.0)]);
            if elite {
                squad.set_ai(crate::sim::squad::RainbowAi::Elite, 7);
            }
            let slots = [squad.others[0].members[0].slot, squad.others[0].members[1].slot];
            let mut ran = false;
            for _ in 0..(0.8 / TICK) as usize {
                let input = stand(&sim);
                squad.tick(&mut sim, HUMAN, input);
                ran |= sim.players[slots[0]].running;
            }
            let cell = format!("{mode:?} {speed:?} elite {elite}");
            assert_eq!(ran, runs, "{cell}: the leader runs");
            assert_eq!(sim.players[slots[0]].player.crouched, crouches, "{cell}: the leader crouches");
            assert_eq!(sim.players[slots[1]].player.crouched, crouches, "{cell}: the man behind takes his posture");
        }
    }
}

#[test]
fn an_roe_step_sets_the_mode_or_the_speed_when_it_is_reached() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[mv(-300.0, 250.0), Step::Mode(RoeMode::Recon), Step::Speed(RoeSpeed::Cautious)]);
    assert_eq!((squad.others[0].mode(), squad.others[0].speed()), (RoeMode::Engage, RoeSpeed::Normal));
    go(&mut sim, &mut squad, 0.5);
    assert_eq!((squad.others[0].mode(), squad.others[0].speed()), (RoeMode::Engage, RoeSpeed::Normal), "not before the move is done");
    go(&mut sim, &mut squad, 5.0);
    assert_eq!((squad.others[0].mode(), squad.others[0].speed()), (RoeMode::Recon, RoeSpeed::Cautious));
}

#[test]
fn the_opening_roe_words_of_a_plan_apply_at_once() {
    let (_, squad) = two_teams(0, 1, (0.0, 0.0), &[Step::Mode(RoeMode::SilentEngage), Step::Speed(RoeSpeed::Blitz), mv(0.0, 100.0)]);
    assert_eq!((squad.others[0].mode(), squad.others[0].speed(), squad.others[0].team.queue.len()), (RoeMode::SilentEngage, RoeSpeed::Blitz, 1));
}

#[test]
fn a_wait_holds_the_team_until_its_go_code_is_given_after_it_got_there_and_then_it_goes_on() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[mv(-300.0, 100.0), Step::WaitFor { code: 0 }, mv(300.0, 100.0)]);
    // A code given before the team gets there does not count
    squad.give_go_code(&sim, 0);
    go(&mut sim, &mut squad, 10.0);
    let held = lead(&sim, &squad.others[0]);
    assert!(flat(held, [-300.0, 0.0, 100.0]) < 120.0, "{held:?}");
    assert_eq!(squad.others[0].team.current(), Some(&Step::WaitFor { code: 0 }));
    assert_eq!(squad.others[0].line(&sim, None).action, "WAIT-A");
    // Another code does not release it either
    squad.give_go_code(&sim, 1);
    go(&mut sim, &mut squad, 3.0);
    assert!(flat(lead(&sim, &squad.others[0]), held) < 30.0);
    assert_eq!(squad.others[0].team.current(), Some(&Step::WaitFor { code: 0 }));
    // Its own does
    squad.give_go_code(&sim, 0);
    go(&mut sim, &mut squad, 10.0);
    assert!(flat(lead(&sim, &squad.others[0]), [300.0, 0.0, 100.0]) < 120.0, "{:?}", lead(&sim, &squad.others[0]));
    assert_eq!(told(&squad).iter().filter(|(s, w)| s == "WaitFor" && *w == "done").count(), 1);
}

#[test]
fn the_go_codes_are_global_so_any_team_waiting_for_one_goes() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[Step::WaitFor { code: 3 }, mv(-300.0, 0.0)]);
    let mut other = squad.sibling();
    let slots = other.raise_team(&mut sim, &[[300.0, 0.0, -200.0]], 0.0);
    assert_eq!(slots.len(), 1);
    other.set_plan(2, &[Step::WaitFor { code: 3 }, mv(300.0, 0.0)], false);
    squad.add_team(other);
    go(&mut sim, &mut squad, 2.0);
    assert!(squad.others.iter().all(|t| matches!(t.team.current(), Some(Step::WaitFor { .. }))));
    assert_eq!(squad.give_go_code(&sim, 3), "Go code: DELTA");
    go(&mut sim, &mut squad, 8.0);
    assert!(squad.others.iter().all(|t| t.team.queue.is_empty() && t.team.current().is_none()), "{:?}", squad.others.iter().map(|t| t.team.current().cloned()).collect::<Vec<_>>());
    assert_eq!(squad.give_go_code(&sim, 4), "No such go code");
}

#[test]
fn a_wait_that_names_no_code_is_not_waited_for() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[Step::WaitFor { code: -1 }, mv(-300.0, 0.0)]);
    go(&mut sim, &mut squad, 6.0);
    assert!(flat(lead(&sim, &squad.others[0]), [-300.0, 0.0, 0.0]) < 120.0);
    assert!(detail_of(&squad, "skipped").iter().any(|d| d.contains("not waited for")));
}

/// A team holds a post until the code that releases it; when the step names none it goes on the
/// moment it is there (no time is held)
fn post_holds(step: Step, code: i32) {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[step.clone()]);
    // Until it is there
    for _ in 0..(10.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if squad.others[0].team.current().is_some() && flat(lead(&sim, &squad.others[0]), [-200.0, 0.0, 100.0]) < 100.0 && squad.others[0].team.cur.as_ref().is_some_and(|r| r.arrived.is_some()) {
            break;
        }
    }
    let at = lead(&sim, &squad.others[0]);
    assert_eq!(squad.others[0].team.current(), Some(&step), "{step:?} is under way at {at:?}");
    let want = flat(at, [-200.0, 0.0, 100.0]);
    assert!(want < 120.0, "{at:?} is {want} from the post");
    if code >= 0 {
        // Another code does not release it
        squad.give_go_code(&sim, (code as usize + 1) % 4);
        go(&mut sim, &mut squad, 2.0);
        assert_eq!(squad.others[0].team.current(), Some(&step));
        squad.give_go_code(&sim, code as usize);
        go(&mut sim, &mut squad, 1.0);
        assert!(squad.others[0].team.current().is_none(), "code {code} did not release it");
    } else {
        go(&mut sim, &mut squad, 0.25);
        assert!(squad.others[0].team.current().is_none(), "no code, and still held");
    }
}

#[test]
fn a_cover_post_is_held_facing_what_it_covers_until_its_code() {
    let step = |code| Step::Cover { at: [-200.0, 0.0, 100.0], watch: [300.0, 0.0, 100.0], code };
    post_holds(step(1), 1);
    post_holds(step(-1), -1);
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[step(2)]);
    go(&mut sim, &mut squad, 9.0);
    let face = squad.others[0].members[0].gunner.facing().0;
    let want = yaw_of(sub([300.0, 0.0, 100.0], lead(&sim, &squad.others[0])));
    assert!(angle_between(face, want).abs() < 35.0, "faces {face}, not {want}");
}

#[test]
fn a_defend_post_is_held_until_its_code() {
    let step = |code| Step::Defend { at: [-200.0, 0.0, 100.0], code };
    post_holds(step(0), 0);
    post_holds(step(-1), -1);
}

#[test]
fn a_snipe_post_is_held_and_it_engages_a_terrorist_at_the_target() {
    let step = |code| Step::Snipe { at: [-200.0, 0.0, 100.0], target: [300.0, 0.0, 100.0], code };
    post_holds(step(3), 3);
    post_holds(step(-1), -1);
    // A terrorist that shows at the target once the sniper is at its post is fought from it
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[step(3)]);
    go(&mut sim, &mut squad, 9.0);
    sim.npcs.push(terrorist_at([300.0, 0.0, 100.0]));
    let mut fought = false;
    for _ in 0..(6.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        fought |= squad.others[0].members[0].target() == Some(0);
    }
    assert!(fought, "the sniper never took the terrorist as its target");
    assert!(flat(lead(&sim, &squad.others[0]), [-200.0, 0.0, 100.0]) < 120.0, "it left its post");
    assert!(matches!(squad.others[0].team.current(), Some(Step::Snipe { .. })));
}

#[test]
fn a_sniper_reports_its_target_gained_and_lost_only_while_holding_fire() {
    use crate::voice::{kind_of, Line};
    let step = Step::Snipe { at: [-200.0, 0.0, 100.0], target: [300.0, 0.0, 100.0], code: 3 };
    let blue = [kind_of("trac1").unwrap(), kind_of("trac2").unwrap()];
    let lost = [kind_of("lost1").unwrap(), kind_of("lost2").unwrap()];
    // Snipers cleared to fire: the sniper does not report
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[step.clone()]);
    squad.snipers_hold = Some(false);
    go(&mut sim, &mut squad, 9.0);
    sim.npcs.push(terrorist_at([300.0, 0.0, 100.0]));
    let mut said = Vec::new();
    for _ in 0..(6.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        said.extend(squad.take_said());
    }
    assert!(!said.iter().any(|s| s.then.is_some_and(|l| matches!(l, Line::Kind(k) if blue.contains(&k)))), "reported while cleared to fire");
    // Snipers told to hold: one report on the tick the target is gained, colour then trac
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[step]);
    squad.snipers_hold = Some(true);
    go(&mut sim, &mut squad, 9.0);
    let _ = squad.take_said();
    sim.npcs.push(terrorist_at([300.0, 0.0, 100.0]));
    let mut said = Vec::new();
    for _ in 0..(6.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        said.extend(squad.take_said());
    }
    let gained: Vec<_> = said.iter().filter(|s| s.line == Line::Kind(kind_of("snred").unwrap()) && s.then.is_some_and(|l| matches!(l, Line::Kind(k) if blue.contains(&k)))).collect();
    assert_eq!(gained.len(), 1, "one report when the target is gained: {said:?}");
    // The target dies: lost
    sim.npcs.clear();
    let mut said = Vec::new();
    for _ in 0..(2.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        said.extend(squad.take_said());
    }
    let gone = said.iter().filter(|s| s.then.is_some_and(|l| matches!(l, Line::Kind(k) if lost.contains(&k)))).count();
    assert_eq!(gone, 1, "one report when the target is lost: {said:?}");
}

/// A door 90 wide at `z`, its leaf across x from -45 to 45, swinging about its end at x = -45
/// (the box room's doors in `add_door` are a point; the room steps need a doorway's width)
fn add_wide_door(sim: &mut Sim, z: f32) {
    add_door(sim, [-45.0, 0.0, z]);
    let d = sim.doors.last_mut().unwrap();
    d.axes = [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]];
    d.center_local = [0.0, 100.0, 45.0];
    // Its latch near the free end, in its own space
    let i = sim.doors.len() - 1;
    sim.knobs.resize(sim.doors.len(), None);
    sim.knobs[i] = Some(([-4.0, 95.0, 78.0], [4.0, 105.0, 86.0]));
}

/// The leaves of the wide doors, door `i` at `zs[i]`, put in the collision world too: a charge goes only on a leaf a ray meets
fn leaves_in_world(sim: &mut Sim, zs: &[f32]) {
    for (i, &z) in zs.iter().enumerate() {
        let door = sim.doors[i].clone();
        sim.world.add_test_leaf(door, [-45.0, 0.0, z - 4.0], [45.0, 200.0, z + 4.0]);
    }
}

/// A floor and nothing else
fn open_ground(sim: &mut Sim) {
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 5000.0, &[]);
}

/// What the game logged
fn logs(events: &[Event]) -> Vec<String> {
    events.iter().filter_map(|e| match e { Event::Log(l) => Some(l.clone()), _ => None }).collect()
}

/// How far past the wide door at z = 100 a point is, into the room beyond (z > 100)
fn past_door(p: V3) -> f32 {
    p[2] - 100.0
}

#[test]
fn a_grenade_step_has_the_member_who_carries_one_throw_it_hard_through_the_doorway_and_the_team_wait_for_it() {
    // The box room is no room: the frag's line from the doorway runs to the far wall and back
    // toward the team, so a lone member is the one who does not call it off
    let at = [0.0, 0.0, 60.0];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at }, mv(-300.0, 0.0)]);
    add_wide_door(&mut sim, 100.0);
    // Open ground: in the box room the line comes back off the far wall to within 600 of the thrower, who counts
    open_ground(&mut sim);
    let slot = squad.others[0].members[0].slot;
    sim.players[slot].grenades_left = 0;
    carry(&mut sim, slot, GrenadeDef::frag(), 2);
    let events = go(&mut sim, &mut squad, 20.0);
    let blasts: Vec<V3> = events.iter().filter_map(|e| match e { Event::Blast { point, .. } => Some(*point), _ => None }).collect();
    assert_eq!(blasts.len(), 1, "{blasts:?} {:?}", detail_of(&squad, "skipped"));
    assert_eq!(sim.players[slot].grenades_left, 1, "the one who carries them threw one");
    assert!(!sim.players[slot].equipped_grenade, "and put the gun back");
    // Thrown hard, as the original lets go at nine tenths of the power
    let thrown = logs(&events).into_iter().find(|l| l.contains("threw a grenade at")).expect("a throw");
    let power: f32 = thrown.split("at ").nth(1).and_then(|s| s.split('%').next()).and_then(|s| s.parse().ok()).unwrap();
    assert!(power >= 90.0, "{thrown}");
    // Then the team goes on with its plan
    assert!(told(&squad).contains(&("GrenadeRoom".to_string(), "done")));
    assert!(flat(lead(&sim, &squad.others[0]), [-300.0, 0.0, 0.0]) < 150.0, "and went on with its plan");
    assert!(detail_of(&squad, "info").iter().any(|d| d.contains("threw a frag grenade")), "{:?}", detail_of(&squad, "info"));
}

#[test]
fn a_frag_is_called_off_when_a_teammate_in_sight_is_near_where_it_would_land() {
    // Three members: the second throws, the leader opens; the floor map has one wall beyond the doorway, and the frag's
    // line ends within 600 of the team in sight of the thrower, who counts himself: the original calls it off
    let at = [0.0, 0.0, 60.0];
    let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -200.0), &[Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at }, mv(-300.0, 0.0)]);
    add_wide_door(&mut sim, 100.0);
    // A wall of the floor map behind the door turns the frag's line back toward them
    sim.sht = Some(strips(vec![strip_at(400.0, -1.0)]));
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    for &s in &slots {
        sim.players[s].grenades_left = 0;
    }
    carry(&mut sim, slots[1], GrenadeDef::frag(), 2);
    let events = go(&mut sim, &mut squad, 16.0);
    assert!(events.iter().all(|e| !matches!(e, Event::Blast { .. })), "no frag thrown");
    assert_eq!(sim.players[slots[1]].grenades_left, 2);
    let skipped = detail_of(&squad, "skipped");
    assert!(skipped.iter().any(|d| d.contains("the frag was called off") && slots.iter().any(|m| d.contains(&format!("slot {m} ")))), "{skipped:?}");
    assert!(flat(lead(&sim, &squad.others[0]), [-300.0, 0.0, 0.0]) < 150.0, "and the plan went on");
}

#[test]
fn a_flashbang_step_throws_the_flashbang_and_not_the_frag_next_to_it() {
    let at = [0.0, 0.0, 60.0];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at }]);
    add_wide_door(&mut sim, 100.0);
    let slot = squad.others[0].members[0].slot;
    sim.equip(slot, &[(Rc::new(GrenadeDef::frag()), 2), (Rc::new(GrenadeDef::flashbang()), 2)]);
    let events = go(&mut sim, &mut squad, 20.0);
    assert_eq!(events.iter().filter(|e| matches!(e, Event::Flash { .. })).count(), 1, "{:?}", detail_of(&squad, "skipped"));
    assert_eq!(events.iter().filter(|e| matches!(e, Event::Blast { .. })).count(), 0);
    assert_eq!(sim.players[slot].grenade_counts(), [2, 1]);
}

// Six operatives died of one frag nobody ordered: men of another team crossed the thrower's line while he wound a flashbang
// up. The look that holds a round for a friend in its way let go of his trigger, which throws the grenade
#[test]
fn a_friend_in_the_way_of_an_elite_thrower_does_not_make_him_let_go_early() {
    let at = [0.0, 0.0, 60.0];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at }]);
    let only_fire = crate::sim::squad::elite::Switches { fire: true, ..crate::sim::squad::elite::Switches::parse(&crate::sim::squad::elite::Switches::NAMES.join(",")).unwrap() };
    squad.set_ai(crate::sim::squad::elite::RainbowAi::Elite, 7);
    squad.set_switches(only_fire);
    add_wide_door(&mut sim, 100.0);
    let slot = squad.others[0].members[0].slot;
    sim.equip(slot, &[(Rc::new(GrenadeDef::frag()), 1), (Rc::new(GrenadeDef::flashbang()), 1)]);
    let mut events = Vec::new();
    let mut crossed = 0;
    for _ in 0..(20.0 / TICK) as usize {
        let p = &sim.players[slot];
        if p.charge_from.is_some_and(|from| sim.time - from > 0.2) {
            // He throws at the doorway: a friend 100 off, on the line to it
            let from = p.player.pos;
            let (dx, dz) = (-from[0], 100.0 - from[2]);
            let far = dx.hypot(dz);
            sim.players[HUMAN].player.pos = [from[0] + dx / far * 100.0, from[1], from[2] + dz / far * 100.0];
            crossed += 1;
        }
        let input = stand(&sim);
        events.extend(squad.tick(&mut sim, HUMAN, input));
    }
    assert!(crossed > 0, "the friend crossed while he wound up");
    let throws: Vec<String> = logs(&events).into_iter().filter(|l| l.contains("threw a grenade at")).collect();
    assert_eq!(throws.len(), 1, "{throws:?}");
    let power: f32 = throws[0].split("at ").nth(1).and_then(|s| s.split('%').next()).and_then(|s| s.parse().ok()).unwrap();
    assert!(power >= 90.0, "{throws:?}");
}

#[test]
fn a_grenade_that_leaves_the_hand_early_is_the_steps_throw_and_no_other_follows_it() {
    let at = [0.0, 0.0, 60.0];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at }]);
    add_wide_door(&mut sim, 100.0);
    let slot = squad.others[0].members[0].slot;
    sim.equip(slot, &[(Rc::new(GrenadeDef::frag()), 1), (Rc::new(GrenadeDef::flashbang()), 1)]);
    let mut events = Vec::new();
    let mut slipped = false;
    for _ in 0..(20.0 / TICK) as usize {
        if !slipped && sim.players[slot].charge_from.is_some_and(|from| sim.time - from > 0.2) {
            sim.players[slot].charge_from = None;
            sim.players[slot].throw = Some(crate::sim::Throw { start: sim.time, charge: 0.2, thrown: false, motion: 0, length: crate::sim::THROW_SECONDS });
            slipped = true;
        }
        let input = stand(&sim);
        events.extend(squad.tick(&mut sim, HUMAN, input));
    }
    assert!(slipped);
    let throws: Vec<String> = logs(&events).into_iter().filter(|l| l.contains("threw a grenade at")).collect();
    assert_eq!(throws.len(), 1, "{throws:?}");
    assert_eq!(sim.players[slot].grenade_counts(), [1, 0], "the frag stays with him");
    assert!(told(&squad).contains(&("GrenadeRoom".to_string(), "done")), "{:?}", detail_of(&squad, "skipped"));
}

#[test]
fn a_flashbang_at_a_shut_door_stacks_the_team_on_both_sides_the_next_opens_and_the_first_throws_through() {
    // Four members; the second and the third carry flashbangs: the second throws, the leader opens
    let at = [0.0, 0.0, 60.0];
    let (mut sim, mut squad) = two_teams(0, 4, (-200.0, -250.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at }]);
    add_wide_door(&mut sim, 100.0);
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    carry(&mut sim, slots[1], GrenadeDef::flashbang(), 2);
    carry(&mut sim, slots[2], GrenadeDef::flashbang(), 2);
    let (thrower, opener) = (slots[1], slots[0]);
    let (mut opened_at, mut flash) = (None, None);
    let mut at_open: Vec<V3> = Vec::new();
    let mut all = Vec::new();
    for _ in 0..(24.0 / TICK) as usize {
        let input = stand(&sim);
        let events = squad.tick(&mut sim, HUMAN, input);
        if opened_at.is_none() && sim.door_states[0].opening {
            opened_at = Some(sim.time);
            at_open = slots.iter().map(|&s| sim.players[s].player.pos).collect();
        }
        if flash.is_none() {
            flash = events.iter().find_map(|e| match e { Event::Flash { point, .. } => Some((sim.time, *point)), _ => None });
        }
        all.extend(events);
    }
    let info = detail_of(&squad, "info");
    let opened_at = opened_at.unwrap_or_else(|| panic!("the shut door was opened: {info:?} {:?}", detail_of(&squad, "skipped")));
    let (flash_at, point) = flash.expect("a flashbang went off");
    assert!(opened_at < flash_at, "the door opened at {opened_at} before the bang at {flash_at}");
    // The stack, 40 out from the doorway on the team's side (z < 100), beside it (|x| > 45): the
    // opener on one side and the thrower first on the other, the rest behind the thrower
    // (the opener has left his spot for the door)
    for (k, p) in at_open.iter().enumerate().filter(|&(k, _)| slots[k] != opener) {
        assert!(p[0].abs() > 45.0 + 10.0, "member {k} stands beside the doorway, not in it: {p:?}");
        // 40 out, or 140 as here, where the door swings to the team's side
        assert!(p[2] < 0.0 && p[2] > 100.0 - 140.0 - 40.0, "member {k} stands 140 out on the team's side: {p:?}");
    }
    let x_of = |slot: usize| at_open[slots.iter().position(|&s| s == slot).unwrap()][0];
    assert!(x_of(thrower) * x_of(opener) < 0.0, "the opener and the thrower are on both sides of the doorway: {at_open:?}");
    assert!(x_of(thrower).abs() < 150.0 && x_of(opener).abs() < 150.0, "both nearest the doorway: {at_open:?}");
    assert!(info.iter().any(|d| d.contains(&format!("opened by slot {opener}"))), "the opener opened it: {info:?}");
    assert!(info.iter().any(|d| d.contains(&format!("slot {thrower} threw a flashbang"))), "{info:?}");
    // (How deep it goes is the cl01 scene's to judge: the box room has no walls round its doorway)
    let _ = point;
    // No one of the team is flashed by its own bang more than the original allows: nobody sees it
    // (but the opener on his way back to his spot, in a room without walls)
    let back = format!("flashed player {opener} ");
    for l in logs(&all).iter().filter(|l| l.contains("flashbang flashed player") && !l.contains(&back)) {
        assert!(!l.contains("Strong"), "{l}");
    }
    assert!(told(&squad).contains(&("GrenadeRoom".to_string(), "done")));
}

#[test]
fn a_grenade_step_with_no_doorway_near_its_point_is_given_up_as_the_original_does() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at: [100.0, 0.0, 250.0] }, mv(-300.0, 0.0)]);
    add_wide_door(&mut sim, -900.0);
    let events = go(&mut sim, &mut squad, 6.0);
    assert!(events.iter().all(|e| !matches!(e, Event::Flash { .. } | Event::Blast { .. })));
    assert!(detail_of(&squad, "skipped").iter().any(|d| d.contains("no doorway within 350")), "{:?}", told(&squad));
}

/// A team with a flashbang to throw on Bravo, as it sets out for the door and as it stands stacked there
pub(crate) fn stacked_for_bravo() -> (TeamState, TeamState) {
    let run = |seconds: f32| {
        let (mut sim, mut squad) = two_teams(0, 2, (-200.0, -250.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: 1, at: [0.0, 0.0, 60.0] }]);
        add_wide_door(&mut sim, 100.0);
        let slot = squad.others[0].members[0].slot;
        carry(&mut sim, slot, GrenadeDef::flashbang(), 1);
        go(&mut sim, &mut squad, seconds);
        squad.others.remove(0).team
    };
    (run(0.1), run(12.0))
}

#[test]
fn a_hold_while_a_grenade_step_winds_up_puts_the_grenade_away() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -300.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, at: [0.0, 0.0, 100.0], n: -1 }]);
    add_wide_door(&mut sim, 100.0);
    leaves_in_world(&mut sim, &[100.0]);
    arm_team(&mut sim, &squad.others[0]);
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    for _ in 0..1800 {
        go(&mut sim, &mut squad, TICK);
        if slots.iter().any(|&s| sim.players[s].charge_from.is_some()) {
            break;
        }
    }
    assert!(slots.iter().any(|&s| sim.players[s].charge_from.is_some()), "{:?}", told(&squad));
    squad.others[0].order = Order::Hold;
    let burst = go(&mut sim, &mut squad, 8.0).iter().any(|e| matches!(e, Event::Flash { .. }));
    assert!(!burst, "it is never let go");
    assert!(slots.iter().all(|&s| !sim.players[s].equipped_grenade && sim.players[s].charge_from.is_none()));
    squad.others[0].order = Order::Follow;
    let went = go(&mut sim, &mut squad, 30.0).iter().filter(|e| matches!(e, Event::Flash { .. })).count();
    assert_eq!(went, 1, "{:?}", told(&squad));
}

#[test]
fn a_grenade_step_waits_for_its_go_code_before_the_door_is_opened() {
    let at = [0.0, 0.0, 60.0];
    let (mut sim, mut squad) = two_teams(0, 2, (-200.0, -250.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: 1, at }]);
    add_wide_door(&mut sim, 100.0);
    let slot = squad.others[0].members[0].slot;
    carry(&mut sim, slot, GrenadeDef::flashbang(), 1);
    go(&mut sim, &mut squad, 12.0);
    assert!(!sim.door_states[0].opening, "the door waits for Bravo");
    squad.give_go_code(&sim, 1);
    let events = go(&mut sim, &mut squad, 12.0);
    assert!(sim.door_states[0].opening);
    assert_eq!(events.iter().filter(|e| matches!(e, Event::Flash { .. })).count(), 1);
}

#[test]
fn a_grenade_step_nobody_can_carry_out_is_skipped_and_logged() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at: [0.0, 0.0, 60.0] }, mv(-300.0, 0.0)]);
    add_wide_door(&mut sim, 100.0);
    // The default loadout is frag grenades: no flashbang
    let events = go(&mut sim, &mut squad, 6.0);
    assert!(events.iter().all(|e| !matches!(e, Event::Flash { .. } | Event::Blast { .. })));
    assert!(detail_of(&squad, "skipped").iter().any(|d| d.contains("no one carries a flashbang")), "{:?}", told(&squad));
    assert!(flat(lead(&sim, &squad.others[0]), [-300.0, 0.0, 0.0]) < 120.0, "and went on");
}

#[test]
fn a_breach_step_has_the_carrier_set_the_charge_go_back_and_blow_the_door() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }, mv(-300.0, -200.0)]);
    add_wide_door(&mut sim, 100.0);
    add_door(&mut sim, [400.0, 0.0, 400.0]);
    leaves_in_world(&mut sim, &[100.0]);
    arm_team(&mut sim, &squad.others[0]);
    let carrier = squad.others[0].members[0].slot;
    let mut set_off_from = None;
    for _ in 0..(24.0 / TICK) as usize {
        let had = !sim.gadgets.placed.is_empty();
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if had && sim.gadgets.placed.is_empty() && set_off_from.is_none() {
            set_off_from = Some(flat(sim.players[carrier].player.pos, sim.doors[0].center(0.0)));
        }
    }
    let info = detail_of(&squad, "info");
    assert!(info.iter().any(|d| d.contains(&format!("slot {carrier} set the charge on door"))), "{info:?} {:?}", detail_of(&squad, "skipped"));
    let from = set_off_from.expect("the charge was set off");
    assert!(from >= 150.0, "the carrier went back before it set the charge off: {from}");
    assert!(sim.gadgets.blown.contains(&0) && sim.door_states[0].open >= 1.0, "the door was blown open");
    assert!(!sim.door_states[1].opening, "the far door was left shut");
    assert!(told(&squad).contains(&("BreachDoor".to_string(), "done")));
    assert_eq!(charges(&sim, carrier), 0, "the charge was spent");
}

/// The box room's door with a team of `n` at (-300, -300) on a breach step with go code `code`
fn breach_team(n: usize, code: i32) -> (Sim, Squad, usize) {
    let (mut sim, mut squad) = two_teams(0, n, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: code }]);
    add_wide_door(&mut sim, 100.0);
    leaves_in_world(&mut sim, &[100.0]);
    arm_team(&mut sim, &squad.others[0]);
    let first = squad.others[0].members[0].slot;
    (sim, squad, first)
}

fn stage(squad: &Squad) -> Option<Stage> {
    squad.others[0].team.cur.as_ref().map(|r| r.stage)
}

/// Run until the breach step is at `at`
fn until_stage(sim: &mut Sim, squad: &mut Squad, at: Stage) {
    for _ in 0..(40.0 / TICK) as usize {
        if stage(squad) == Some(at) {
            return;
        }
        go(sim, squad, TICK);
    }
    panic!("{at:?} never came: {:?} {:?}", stage(squad), told(squad));
}

#[test]
fn a_go_code_given_during_a_hold_sets_the_charge_off_at_once() {
    let (mut sim, mut squad, _) = breach_team(2, 0);
    until_stage(&mut sim, &mut squad, Stage::Detonate);
    squad.hold_team(1, true);
    go(&mut sim, &mut squad, 8.0);
    assert!(!sim.gadgets.blown.contains(&0), "no code yet");
    squad.give_go_code(&sim, 0);
    go(&mut sim, &mut squad, 0.5);
    assert!(sim.gadgets.blown.contains(&0), "{:?}", detail_of(&squad, "info"));
    assert!(squad.others[0].holding(), "and the team is held still");
}

#[test]
fn a_charge_with_no_code_waits_for_the_end_of_the_hold_and_the_way_back_is_walked() {
    let (mut sim, mut squad, carrier) = breach_team(2, -1);
    until_stage(&mut sim, &mut squad, Stage::Back);
    squad.hold_team(1, true);
    let from = sim.players[carrier].player.pos;
    go(&mut sim, &mut squad, 12.0);
    assert!(flat(sim.players[carrier].player.pos, from) > 100.0, "the way back is not stopped");
    assert!(!sim.gadgets.blown.contains(&0), "no code: not while held");
    squad.hold_team(1, false);
    go(&mut sim, &mut squad, 2.0);
    assert!(sim.gadgets.blown.contains(&0), "{:?}", detail_of(&squad, "info"));
}

#[test]
fn a_hold_stops_the_walks_to_the_door_and_to_the_charge_and_gives_nothing_up() {
    for at in [Stage::Go, Stage::Place] {
        let (mut sim, mut squad, _) = breach_team(2, -1);
        until_stage(&mut sim, &mut squad, at);
        squad.hold_team(1, true);
        let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
        let from: Vec<V3> = slots.iter().map(|&s| sim.players[s].player.pos).collect();
        go(&mut sim, &mut squad, 40.0);
        for (&s, from) in slots.iter().zip(from) {
            assert!(flat(sim.players[s].player.pos, from) < 20.0, "{at:?}: slot {s} walked in the hold");
        }
        assert_eq!(stage(&squad), Some(at), "{:?}", told(&squad));
        squad.hold_team(1, false);
        go(&mut sim, &mut squad, 30.0);
        assert!(sim.gadgets.blown.contains(&0), "{at:?}: {:?} {:?}", detail_of(&squad, "info"), detail_of(&squad, "skipped"));
    }
}

#[test]
fn the_last_leaf_blown_in_a_held_breach_of_the_players_order_ends_the_step_once() {
    for at in [Stage::Go, Stage::Place] {
        let (mut sim, mut squad, _) = breach_team(2, -1);
        until_stage(&mut sim, &mut squad, at);
        squad.others[0].team.cur.as_mut().unwrap().item.order = true;
        squad.hold_team(1, true);
        sim.gadgets.blown.push(0);
        go(&mut sim, &mut squad, 2.0);
        assert_eq!(stage(&squad), None, "{at:?}: closed in the hold");
        // Another order does not bring it back
        squad.others[0].push_front(mv(-300.0, -200.0));
        squad.hold_team(1, false);
        go(&mut sim, &mut squad, 2.0);
        let done = told(&squad).iter().filter(|t| **t == ("BreachDoor".to_string(), "done")).count();
        assert_eq!((done, stage(&squad)), (1, None), "{at:?}: {:?}", told(&squad));
    }
}

#[test]
fn a_carrier_held_just_short_of_his_place_for_the_charge_walks_no_further() {
    let (mut sim, mut squad, carrier) = breach_team(2, -1);
    until_stage(&mut sim, &mut squad, Stage::Place);
    go(&mut sim, &mut squad, TICK);
    let to = squad.others[0].spots.iter().find(|s| s.slot == carrier).expect("his place").at;
    let y = sim.players[carrier].player.pos[1];
    // Short of his place on the straight way in: further from the door than it, by 30
    let c = sim.doors[0].center(0.0);
    let (dx, dz) = (to[0] - c[0], to[2] - c[2]);
    let l = dx.hypot(dz);
    sim.players[carrier].player.pos = [to[0] + dx / l * 30.0, y, to[2] + dz / l * 30.0];
    let from = sim.players[carrier].player.pos;
    squad.hold_team(1, true);
    go(&mut sim, &mut squad, 5.0);
    let moved = flat(sim.players[carrier].player.pos, from);
    assert!(moved < 3.0, "walked {moved} in the hold");
}

#[test]
fn a_code_given_in_a_hold_before_the_charge_is_set_counts_for_less_than_5_seconds() {
    let (mut sim, mut squad, _) = breach_team(2, 0);
    sim.plan_execution = true;
    until_stage(&mut sim, &mut squad, Stage::Go);
    squad.hold_team(1, true);
    squad.give_go_code(&sim, 0);
    go(&mut sim, &mut squad, 8.0);
    squad.hold_team(1, false);
    until_stage(&mut sim, &mut squad, Stage::Detonate);
    go(&mut sim, &mut squad, 2.0);
    assert!(!sim.gadgets.blown.contains(&0), "the code is over: {:?}", detail_of(&squad, "info"));
    squad.give_go_code(&sim, 0);
    go(&mut sim, &mut squad, 1.0);
    assert!(sim.gadgets.blown.contains(&0), "{:?}", detail_of(&squad, "info"));
}

/// A team of three on a breach ordered by the player, run to `at`, its carrier first in the file
fn ordered_breach(code: i32, at: Stage) -> (Sim, Squad, usize) {
    let (mut sim, mut squad, carrier) = breach_team(3, code);
    sim.players[carrier].demolitions = 100.0;
    until_stage(&mut sim, &mut squad, at);
    assert_eq!(squad.others[0].team.cur.as_ref().unwrap().thrower, Some(carrier));
    squad.others[0].team.cur.as_mut().unwrap().item.order = true;
    (sim, squad, carrier)
}

fn outcomes(squad: &Squad) -> Vec<&'static str> {
    told(squad).into_iter().filter(|t| t.0 == "BreachDoor" && t.1 != "info").map(|t| t.1).collect()
}

#[test]
fn a_door_blown_open_is_done_though_the_carrier_falls_right_after() {
    let (mut sim, mut squad, carrier) = ordered_breach(-1, Stage::After);
    sim.players[carrier].hp = 0.0;
    sim.players[carrier].respawn_at = Some(f32::INFINITY);
    go(&mut sim, &mut squad, 8.0);
    assert_eq!(outcomes(&squad), ["done"], "{:?}", detail_of(&squad, "skipped"));
}

#[test]
fn a_carrier_the_player_takes_over_before_the_charge_is_set_is_replaced() {
    for held in [false, true] {
        let (mut sim, mut squad, carrier) = ordered_breach(-1, Stage::Place);
        if held {
            squad.hold_team(1, true);
        }
        assert_eq!(squad.switch_team(&mut sim, HUMAN, 1), Some(carrier));
        squad.tick(&mut sim, carrier, Input::default());
        let now = squad.team.cur.as_ref().and_then(|r| r.thrower);
        assert!(now.is_some_and(|s| s != carrier), "held {held}: {now:?}");
    }
}

#[test]
fn a_carrier_the_player_takes_over_after_the_charge_is_set_leaves_the_step() {
    for held in [false, true] {
        let (mut sim, mut squad, carrier) = ordered_breach(-1, Stage::Back);
        if held {
            squad.hold_team(1, true);
        }
        assert_eq!(squad.switch_team(&mut sim, HUMAN, 1), Some(carrier));
        squad.tick(&mut sim, carrier, Input::default());
        assert!(squad.team.cur.is_none(), "held {held}");
        assert!(!sim.gadgets.placed.is_empty() && !sim.gadgets.blown.contains(&0), "the charge is the player's");
    }
}

#[test]
fn a_carrier_held_as_he_sets_the_charge_walks_back_and_not_to_where_he_set_it_from() {
    let (mut sim, mut squad, carrier) = breach_team(2, -1);
    until_stage(&mut sim, &mut squad, Stage::Place);
    for _ in 0..(20.0 / TICK) as usize {
        if sim.gadgets.hold_of(carrier).is_some() {
            break;
        }
        go(&mut sim, &mut squad, TICK);
    }
    assert!(sim.gadgets.hold_of(carrier).is_some(), "at work on the door");
    let spot = squad.others[0].spots.iter().find(|s| s.slot == carrier).expect("his place").at;
    // Off to one side of it, still within reach of the door
    sim.players[carrier].player.pos = [spot[0] + 30.0, sim.players[carrier].player.pos[1], spot[2]];
    squad.hold_team(1, true);
    until_stage(&mut sim, &mut squad, Stage::Back);
    let back = squad.others[0].team.cur.as_ref().unwrap().goal.unwrap();
    let at = squad.others[0].spots.iter().find(|s| s.slot == carrier).map(|s| s.at);
    assert!(at.is_none_or(|at| flat(at, back) < 1.0), "{at:?}, back {back:?}");
}

#[test]
fn a_code_taken_for_the_charge_stays_taken_while_the_team_gets_clear() {
    if crate::test_data_missing() {
        return;
    }
    let (mut sim, mut squad, carrier) = charge_set();
    sim.plan_execution = true;
    until_stage(&mut sim, &mut squad, Stage::Detonate);
    let other = squad.others[0].members.iter().map(|m| m.slot).find(|&s| s != carrier).unwrap();
    let charge = sim.gadgets.placed[0].pos;
    let near = [charge[0], 0.0, charge[2] - 50.0];
    let far = sim.players[other].player.pos;
    sim.players[other].player.pos = near;
    assert!(sim.charge_endangers(carrier, other, near), "by the door he is in the blast");
    squad.give_go_code(&sim, 0);
    // Kept there for longer than the code counts
    for _ in 0..(5.5 / TICK) as usize {
        sim.players[other].player.pos = near;
        go(&mut sim, &mut squad, TICK);
    }
    assert!(!sim.gadgets.placed.is_empty(), "he is not clear");
    sim.players[other].player.pos = far;
    go(&mut sim, &mut squad, 1.0);
    assert!(sim.gadgets.placed.is_empty(), "{:?} {:?}", detail_of(&squad, "info"), detail_of(&squad, "skipped"));
}

// Held by a landing when the order to set it off comes, the carrier sets it off once he is up
#[test]
fn a_charge_order_waits_for_a_carrier_who_is_landing() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }]);
    add_wide_door(&mut sim, 100.0);
    leaves_in_world(&mut sim, &[100.0]);
    arm_team(&mut sim, &squad.others[0]);
    let carrier = squad.others[0].members[0].slot;
    let mut landed = false;
    for _ in 0..(40.0 / TICK) as usize {
        // Gone back, the order to set it off not yet given
        if !landed && squad.others[0].team.cur.as_ref().is_some_and(|r| r.stage == Stage::Detonate) {
            sim.players[carrier].plunge.landed = Some((sim.time, sim.time + 3.0));
            landed = true;
        }
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
    }
    assert!(landed, "he went back");
    assert!(sim.gadgets.placed.is_empty() && sim.gadgets.blown.contains(&0), "{:?}", detail_of(&squad, "info"));
}

// A carrier who needs sixteen seconds for the charge has them
#[test]
fn a_carrier_poor_at_demolitions_has_the_time_he_needs_for_the_charge() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }]);
    add_wide_door(&mut sim, 100.0);
    leaves_in_world(&mut sim, &[100.0]);
    arm_team(&mut sim, &squad.others[0]);
    sim.charge_rules = true;
    for m in &squad.others[0].members {
        sim.players[m.slot].demolitions = 25.0;
    }
    go(&mut sim, &mut squad, 32.0);
    assert!(sim.gadgets.blown.contains(&0), "{:?} {:?}", detail_of(&squad, "info"), detail_of(&squad, "skipped"));
}

/// Work that is broken off and begun again and again ends with the step skipped
#[test]
fn a_carrier_who_never_gets_the_charge_done_gives_the_step_up() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }]);
    add_wide_door(&mut sim, 100.0);
    leaves_in_world(&mut sim, &[100.0]);
    arm_team(&mut sim, &squad.others[0]);
    sim.charge_rules = true;
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    for &slot in &slots {
        sim.players[slot].demolitions = 25.0;
    }
    let mut worked = false;
    for _ in 0..90 {
        go(&mut sim, &mut squad, 0.5);
        for &slot in &slots {
            worked |= sim.gadgets.hold_of(slot).is_some();
            sim.release_fire(slot);
        }
    }
    assert!(worked, "he set to work");
    assert!(told(&squad).contains(&("BreachDoor".to_string(), "skipped")), "{:?}", told(&squad));
}

#[test]
fn a_carrier_who_falls_before_the_charge_is_set_is_replaced_by_the_next_best() {
    let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }]);
    add_wide_door(&mut sim, 100.0);
    leaves_in_world(&mut sim, &[100.0]);
    arm_team(&mut sim, &squad.others[0]);
    sim.charge_rules = true;
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    for (&slot, skill) in slots.iter().zip([50.0, 90.0, 80.0]) {
        sim.players[slot].demolitions = skill;
    }
    go(&mut sim, &mut squad, 0.5);
    assert_eq!(squad.others[0].team.cur.as_ref().unwrap().thrower, Some(slots[1]));
    sim.players[slots[1]].hp = 0.0;
    sim.players[slots[1]].respawn_at = Some(f32::INFINITY);
    go(&mut sim, &mut squad, 30.0);
    let info = detail_of(&squad, "info");
    assert!(info.iter().any(|d| d.contains(&format!("slot {} set the charge on door", slots[2]))), "{info:?} {:?}", detail_of(&squad, "skipped"));
    assert!(sim.gadgets.blown.contains(&0));
}

#[test]
fn the_best_at_demolitions_sets_the_charge_wherever_he_stands_in_the_file() {
    for skills in [[80.0, 50.0, 20.0], [50.0, 80.0, 20.0], [20.0, 50.0, 80.0], [80.0, 80.0, 50.0]] {
        let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }]);
        add_wide_door(&mut sim, 100.0);
        arm_team(&mut sim, &squad.others[0]);
        let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
        for (&slot, skill) in slots.iter().zip(skills) {
            sim.players[slot].demolitions = skill;
        }
        let best = slots[skills.iter().position(|&s| s == 80.0).unwrap()];
        go(&mut sim, &mut squad, 0.2);
        assert_eq!(squad.others[0].team.cur.as_ref().unwrap().thrower, Some(best), "{skills:?}");
    }
}

#[test]
fn the_best_at_grenades_of_those_who_carry_one_throws_into_a_room() {
    let (mut sim, mut squad) = two_teams(0, 3, (-200.0, -250.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: 1, at: [0.0, 0.0, 60.0] }]);
    add_wide_door(&mut sim, 100.0);
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    for (&slot, skill) in slots.iter().zip([50.0, 90.0, 80.0]) {
        sim.players[slot].grenades_skill = skill;
        // The second, the best of all, has none
        if slot != slots[1] {
            carry(&mut sim, slot, GrenadeDef::flashbang(), 1);
        }
    }
    go(&mut sim, &mut squad, 0.2);
    assert_eq!(squad.others[0].team.cur.as_ref().unwrap().thrower, Some(slots[2]));
}

/// A gun from the kit files, when the data is here
fn kit_gun(file: &str) -> Option<Rc<crate::weapon::Weapon>> {
    crate::weapon::read(Path::new(&format!("data/kit/{file}"))).ok().map(Rc::new)
}

#[test]
fn a_breach_with_no_charge_has_the_member_with_a_shotgun_shoot_the_lock_open() {
    let Some(shotgun) = kit_gun("pw_shotgun.wpn") else { return };
    let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }]);
    add_wide_door(&mut sim, 100.0);
    // The latch's rule: this door is in no collision world, so no round can strike its leaf
    sim.door_destroyed = false;
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    // The third carries a shotgun as its primary; the others the default gun
    sim.arm(slots[2], &[(shotgun, 3)]);
    let before = sim.players[slots[2]].ammo + sim.players[slots[2]].reserve;
    let mut near_when_open = None;
    for _ in 0..(16.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        if near_when_open.is_none() && sim.door_states[0].opening {
            near_when_open = Some(flat(sim.players[slots[2]].player.pos, sim.doors[0].center(0.0)));
        }
    }
    let info = detail_of(&squad, "info");
    assert!(info.iter().any(|d| d.contains(&format!("slot {} shoots the lock", slots[2]))), "the one with the shotgun: {info:?}");
    assert!(info.iter().any(|d| d.contains(&format!("slot {} shot the lock of door", slots[2]))), "{info:?} {:?}", detail_of(&squad, "skipped"));
    assert!(sim.players[slots[2]].ammo + sim.players[slots[2]].reserve < before, "it fired");
    let near = near_when_open.expect("the door was shot open");
    // Its point, on the leaf itself, is not before the door: 90 out from it is walked to, and shot from within 65 of that
    assert!(near <= room::SHOOT_REACH + 90.0, "from within 65 of the point: {near}");
    assert!(sim.door_states[0].open >= 1.0);
    assert!(told(&squad).contains(&("BreachDoor".to_string(), "done")));
}

/// Of several with a loaded shotgun the best at demolitions shoots the lock, wherever he stands in the file
#[test]
fn the_best_at_demolitions_of_those_with_a_shotgun_shoots_the_lock() {
    let Some(shotgun) = kit_gun("pw_shotgun.wpn") else { return };
    for (skills, best) in [([90.0, 40.0, 60.0], 2), ([90.0, 60.0, 40.0], 1), ([90.0, 50.0, 50.0], 1)] {
        let (mut sim, squad) = two_teams(0, 3, (-300.0, -300.0), &[]);
        let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
        for (&slot, skill) in slots.iter().zip(skills) {
            sim.players[slot].demolitions = skill;
        }
        for &slot in &slots[1..] {
            sim.arm(slot, &[(shotgun.clone(), 3)]);
        }
        assert_eq!(super::lock_shooter(&sim, &slots), Some(slots[best]), "{skills:?}");
    }
}

// Doors taking damage, the game's own chart: the shotgun takes the lock's points and the door is kicked open
#[test]
fn a_breach_with_no_charge_kicks_a_damageable_door_open_with_the_shotgun() {
    let Some(shotgun) = kit_gun("pw_shotgun.wpn") else { return };
    let Ok(gunfire) = crate::gfcm::read(Path::new("data/kit/gfcm.txt")) else { return };
    let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }]);
    add_wide_door(&mut sim, 100.0);
    sim.door_destroyed = true;
    sim.gunfire = Some(gunfire);
    // The leaf where the door stands, so that a round strikes it
    sim.world = crate::collision::CollisionWorld::floor_with_door(0.0, 3000.0, &[], ([-45.0, 0.0, 98.0], [45.0, 200.0, 102.0]));
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    sim.arm(slots[2], &[(shotgun, 3)]);
    go(&mut sim, &mut squad, 16.0);
    assert!(sim.door_states[0].open >= 1.0, "{:?}", detail_of(&squad, "skipped"));
    assert!(!sim.door_states[0].gone, "no shotgun destroys a door");
}

#[test]
fn with_no_charge_and_no_loaded_shotgun_on_the_team_the_door_is_opened_as_a_door_is() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }]);
    add_wide_door(&mut sim, 100.0);
    // The default gun is no shotgun; a shotgun with no rounds is none either
    if let Some(shotgun) = kit_gun("pw_shotgun.wpn") {
        let slot = squad.others[0].members[1].slot;
        sim.arm(slot, &[(shotgun, 0)]);
        (sim.players[slot].ammo, sim.players[slot].reserve) = (0, 0);
    }
    go(&mut sim, &mut squad, 14.0);
    assert!(detail_of(&squad, "info").iter().any(|d| d.contains("no breaching charge and no shotgun on the team")), "{:?}", detail_of(&squad, "info"));
    assert!(sim.door_states[0].opening && sim.door_states[0].open > 0.9);
    assert!(told(&squad).contains(&("BreachDoor".to_string(), "done")));
}

/// A team of `n` with no charge at a BreachDoor step whose point is before the door, its men of `guns` with a shotgun and
/// three loads of shells spare, the later in `guns` the worse at demolitions
fn no_charge_team(n: usize, guns: &[usize], code: i32) -> Option<(Sim, Squad, Vec<usize>)> {
    let shotgun = kit_gun("pw_shotgun.wpn")?;
    let (mut sim, squad) = two_teams(0, n, (-300.0, -300.0), &[Step::BreachDoor { at: BREACH_POINT, n: code }]);
    add_wide_door(&mut sim, 100.0);
    // The latch's rule: this door is in no collision world, so no round can strike its leaf
    sim.door_destroyed = false;
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    for (k, &g) in guns.iter().enumerate() {
        sim.arm(slots[g], &[(shotgun.clone(), 3)]);
        sim.players[slots[g]].demolitions = 90.0 - 10.0 * k as f32;
    }
    Some((sim, squad, slots))
}

const BREACH_POINT: V3 = [0.0, 0.0, 40.0];

fn says(squad: &Squad, what: &str, words: &str) -> bool {
    detail_of(squad, what).iter().any(|d| d.contains(words))
}

fn shut(sim: &Sim) -> bool {
    sim.door_states[0].open == 0.0 && !sim.door_states[0].opening
}

/// Runs until the shooting has a man, for half a minute at most
fn until_picked(sim: &mut Sim, squad: &mut Squad) -> usize {
    for _ in 0..(30.0 / TICK) as usize {
        go(sim, squad, TICK);
        if let Some(s) = squad.others[0].team.cur.as_ref().and_then(|r| r.opener) {
            return s;
        }
    }
    panic!("no one was picked: {:?}", told(squad));
}

#[test]
fn a_team_with_no_charge_gathers_at_the_point_and_the_shooter_fires_from_by_it() {
    let Some((mut sim, mut squad, _)) = no_charge_team(3, &[2], -1) else { return };
    let shooter = until_picked(&mut sim, &mut squad);
    let mut from = None;
    for _ in 0..(30.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        if from.is_none() && !shut(&sim) {
            from = Some(length(sub(sim.players[shooter].player.pos, BREACH_POINT)));
        }
    }
    let from = from.unwrap_or_else(|| panic!("shot open: {:?} {:?}", told(&squad), detail_of(&squad, "info")));
    assert!(from <= 66.0, "within 65 of the point: {from}");
    assert!(says(&squad, "done", "shot open"), "{:?}", told(&squad));
}

#[test]
fn no_one_is_picked_to_shoot_while_a_man_is_left_behind() {
    let Some((mut sim, mut squad, slots)) = no_charge_team(3, &[0], -1) else { return };
    sim.original_brain = true;
    let far = [-900.0, 0.0, -900.0];
    for _ in 0..(10.0 / TICK) as usize {
        sim.players[slots[2]].player.pos = far;
        go(&mut sim, &mut squad, TICK);
    }
    assert!(shut(&sim) && squad.others[0].team.cur.as_ref().is_some_and(|r| r.opener.is_none()), "{:?}", detail_of(&squad, "info"));
    sim.players[slots[2]].player.pos = [-70.0, 0.0, -60.0];
    go(&mut sim, &mut squad, 20.0);
    assert!(!shut(&sim), "{:?} {:?}", told(&squad), detail_of(&squad, "info"));
}

#[test]
fn a_door_is_not_shot_open_before_the_steps_go_code() {
    let Some((mut sim, mut squad, _)) = no_charge_team(2, &[1], 0) else { return };
    go(&mut sim, &mut squad, 40.0);
    assert!(shut(&sim), "no code, no shot");
    assert_eq!(squad.others[0].team.door_code(), Some(0), "{:?}", told(&squad));
    squad.give_go_code(&sim, 0);
    go(&mut sim, &mut squad, 10.0);
    assert!(!shut(&sim), "{:?} {:?}", told(&squad), detail_of(&squad, "info"));
}

#[test]
fn a_man_in_the_line_holds_the_shot_for_as_long_as_he_stands_there() {
    let Some((mut sim, mut squad, _)) = no_charge_team(2, &[1], -1) else { return };
    sim.players[HUMAN].player.pos = [20.0, 0.0, 75.0];
    // Short of the time after which the shot is passed on
    go(&mut sim, &mut squad, 12.0);
    assert!(shut(&sim), "{:?}", told(&squad));
    assert!(detail_of(&squad, "skipped").is_empty(), "no time limit: {:?}", detail_of(&squad, "skipped"));
    assert!(says(&squad, "info", "line of fire"), "{:?}", detail_of(&squad, "info"));
    sim.players[HUMAN].player.pos = [-300.0, 0.0, -100.0];
    go(&mut sim, &mut squad, 15.0);
    assert!(!shut(&sim), "{:?}", detail_of(&squad, "info"));
}

#[test]
fn a_teammate_in_the_shooters_line_makes_way() {
    let Some((mut sim, mut squad, slots)) = no_charge_team(3, &[2], -1) else { return };
    until_picked(&mut sim, &mut squad);
    // Where he stands while the shooter works is in the line
    let place = [20.0, 0.0, 75.0];
    sim.players[slots[1]].player.pos = place;
    let r = squad.others[0].team.cur.as_mut().expect("shooting");
    r.lock.stays.iter_mut().filter(|s| s.slot == slots[1]).for_each(|s| s.at = place);
    go(&mut sim, &mut squad, 20.0);
    assert!(!shut(&sim), "{:?} {:?}", told(&squad), detail_of(&squad, "info"));
}

#[test]
fn another_takes_over_when_the_shooter_falls_or_has_no_shells_left() {
    for fall in [true, false] {
        let Some((mut sim, mut squad, slots)) = no_charge_team(3, &[1, 2], 0) else { return };
        go(&mut sim, &mut squad, 20.0);
        squad.give_go_code(&sim, 0);
        assert_eq!(until_picked(&mut sim, &mut squad), slots[1], "the best at demolitions");
        if fall {
            sim.players[slots[1]].hp = 0.0;
        } else {
            // Nothing outside the gun
            sim.players[slots[1]].reserve = 0;
        }
        go(&mut sim, &mut squad, 20.0);
        assert!(says(&squad, "info", &format!("slot {} shoots the lock", slots[2])), "fall {fall}: {:?}", detail_of(&squad, "info"));
        assert!(!shut(&sim), "fall {fall}: {:?}", told(&squad));
    }
}

#[test]
fn the_rounds_in_the_gun_are_still_fired_when_no_one_else_can_shoot() {
    let Some((mut sim, mut squad, slots)) = no_charge_team(2, &[1], -1) else { return };
    until_picked(&mut sim, &mut squad);
    sim.players[slots[1]].reserve = 0;
    go(&mut sim, &mut squad, 10.0);
    assert!(!shut(&sim) && says(&squad, "done", "shot open"), "{:?} {:?}", told(&squad), detail_of(&squad, "info"));
}

#[test]
fn a_man_with_nothing_outside_the_gun_or_no_skill_at_demolitions_is_not_picked() {
    let Some((mut sim, _squad, slots)) = no_charge_team(3, &[1, 2], -1) else { return };
    sim.players[slots[1]].reserve = 0;
    sim.players[slots[2]].demolitions = 0.0;
    assert_eq!(super::lock_shooter(&sim, &slots), None);
}

#[test]
fn a_door_opened_by_someone_else_ends_the_step() {
    let Some((mut sim, mut squad, _)) = no_charge_team(2, &[1], 0) else { return };
    go(&mut sim, &mut squad, 20.0);
    sim.door_states[0].open = 1.0;
    sim.door_states[0].head(true);
    go(&mut sim, &mut squad, 1.0);
    assert!(says(&squad, "done", "already open"), "{:?}", told(&squad));
}

#[test]
fn a_jammed_door_ends_the_step_when_the_shooting_would_begin() {
    let Some((mut sim, mut squad, _)) = no_charge_team(2, &[1], -1) else { return };
    sim.locked_doors = true;
    sim.gadgets.jammed.push(0);
    go(&mut sim, &mut squad, 30.0);
    assert!(says(&squad, "skipped", "jammed"), "{:?} {:?}", told(&squad), detail_of(&squad, "info"));
}

#[test]
fn with_no_shotgun_the_door_is_opened_by_hand_after_the_go_code() {
    let Some((mut sim, mut squad, _)) = no_charge_team(2, &[], 0) else { return };
    go(&mut sim, &mut squad, 30.0);
    assert!(shut(&sim), "not before the code: {:?}", told(&squad));
    squad.give_go_code(&sim, 0);
    go(&mut sim, &mut squad, 10.0);
    assert!(!shut(&sim), "{:?} {:?}", told(&squad), detail_of(&squad, "info"));
    assert!(says(&squad, "info", "no breaching charge and no shotgun on the team"), "{:?}", detail_of(&squad, "info"));
}

#[test]
fn an_automatic_door_is_not_shot_the_team_goes_to_the_point() {
    let Some((mut sim, mut squad, _)) = no_charge_team(2, &[1], -1) else { return };
    sim.auto_doors = true;
    sim.doors[0].auto = true;
    go(&mut sim, &mut squad, 20.0);
    assert!(shut(&sim) && says(&squad, "done", "went to the point"), "{:?}", told(&squad));
}

#[test]
fn a_breach_step_with_no_doorway_near_goes_to_the_point() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: 0 }]);
    arm_team(&mut sim, &squad.others[0]);
    go(&mut sim, &mut squad, 10.0);
    assert!(detail_of(&squad, "done").iter().any(|d| d.contains("no doorway near the point")), "{:?}", told(&squad));
    assert!(flat(lead(&sim, &squad.others[0]), [0.0, 0.0, 100.0]) < 120.0);
}

#[test]
fn a_room_clear_sends_the_members_to_its_sectors_in_file_order_and_ends_when_all_are_there() {
    let at = [0.0, 0.0, 200.0];
    let (mut sim, mut squad) = two_teams(0, 3, (-100.0, -250.0), &[Step::ClearRoom { at }]);
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    // Where they are when it ends: afterwards the team goes back into file behind its leader
    let mut p: Vec<V3> = Vec::new();
    for _ in 0..(14.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        if told(&squad).contains(&("ClearRoom".to_string(), "done")) {
            p = slots.iter().map(|&s| sim.players[s].player.pos).collect();
            break;
        }
    }
    assert!(!p.is_empty(), "{:?}", told(&squad));
    assert!(detail_of(&squad, "done").iter().any(|d| d.contains("cleared")), "{:?}", detail_of(&squad, "done"));
    // The first ahead of the point, the second and third to its sides, 180 from it
    for q in &p {
        assert!((flat(*q, at) - 180.0).abs() < 40.0, "a member at a sector 180 from the point: {p:?}");
    }
    assert!(p[0][2] > at[2] + 140.0, "the first ahead: {p:?}");
    assert!(p[1][0] * p[2][0] < 0.0, "the next two left and right: {p:?}");
}

#[test]
fn a_member_at_its_sector_turns_to_a_shot_behind_it_ahead_of_the_way_its_step_faces() {
    let at = [0.0, 0.0, 200.0];
    let (mut sim, mut squad) = two_teams(0, 2, (-100.0, -250.0), &[Step::ClearRoom { at }]);
    sim.heard_look = true;
    let slot = squad.others[0].members[0].slot;
    // The room clear holds the members off a shot until they are at their sectors
    let mut arrived = false;
    for _ in 0..(12.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        let t = &squad.others[0];
        if !t.spots.is_empty() && t.members.iter().all(|m| !Squad::clearing_off_slot(&t.team, &sim, m.slot)) {
            arrived = true;
            break;
        }
    }
    assert!(arrived, "{:?}", told(&squad));
    let spot = squad.others[0].spots.iter().find(|s| s.slot == slot).copied().expect("its spot");
    let face = yaw_of(sub(spot.face, spot.at));
    run_to_face(&mut sim, &mut squad, slot, face);
    let pos = sim.players[slot].player.pos;
    let heard = {
        let w = crate::net::bot::horizontal(face + 180.0);
        [pos[0] + w[0] * 400.0, pos[1], pos[2] + w[2] * 400.0]
    };
    let shot = Event::CharacterShot { npc: 0, start: heard, end: heard };
    squad.others[0].hear(&sim, usize::MAX, &[shot]);
    let look = squad.others[0].members.iter().find(|m| m.slot == slot).and_then(|m| m.look);
    assert!(look.is_some(), "no look");
    // It keeps the way its step faces in the pause, then faces the shot
    go(&mut sim, &mut squad, 0.2);
    let yaw = |sim: &Sim, squad: &Squad| squad.others[0].members.iter().find(|m| m.slot == slot).unwrap().gunner.facing().0;
    assert!(angle_between(yaw(&sim, &squad), face).abs() < 8.0, "turned in the pause");
    go(&mut sim, &mut squad, 1.0);
    let want = yaw_of(sub(heard, sim.players[slot].player.pos));
    assert!(angle_between(yaw(&sim, &squad), want).abs() < 15.0, "faces {} not {want}", yaw(&sim, &squad));
}

/// Runs until `slot` of the second team faces `yaw` (its step's facing), within 1 s
fn run_to_face(sim: &mut Sim, squad: &mut Squad, slot: usize, yaw: f32) {
    for _ in 0..(1.0 / TICK) as usize {
        let f = squad.others[0].members.iter().find(|m| m.slot == slot).unwrap().gunner.facing().0;
        if angle_between(f, yaw).abs() < 3.0 {
            return;
        }
        go(sim, squad, TICK);
    }
}

#[test]
fn after_an_ordered_flashbang_the_team_goes_into_the_room_when_the_setting_is_on_and_not_when_off() {
    for entry in [true, false] {
        let (mut sim, mut squad) = room(2);
        squad.set_plan(0, &[], true);
        squad.room_entry = entry;
        add_wide_door(&mut sim, 100.0);
        let slots: Vec<usize> = squad.members.iter().map(|m| m.slot).collect();
        carry(&mut sim, slots[0], GrenadeDef::flashbang(), 1);
        // The player looks at the floor just before the door
        let eye = sim.eye(HUMAN);
        let to = sub([0.0, 0.0, 80.0], eye);
        assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::TeamFlash, Some((yaw_of(to), crate::net::bot::pitch_of(to))), None), "Team: Flashbang Room");
        let (mut flashes, mut most_inside, mut ended) = (0, 0, None);
        for _ in 0..(40.0 / TICK) as usize {
            let input = stand(&sim);
            let events = squad.tick(&mut sim, HUMAN, input);
            flashes += events.iter().filter(|e| matches!(e, Event::Flash { .. })).count();
            if flashes > 0 {
                most_inside = most_inside.max(slots.iter().filter(|&&s| past_door(sim.players[s].player.pos) > 50.0).count());
            }
            let last = if entry { "ClearRoom" } else { "GrenadeRoom" };
            if ended.is_none() && told(&squad).contains(&(last.to_string(), "done")) {
                ended = Some(sim.time);
            }
            if ended.is_some_and(|t| sim.time > t + 3.0) {
                break;
            }
        }
        assert_eq!(flashes, 1, "{:?} {:?}", told(&squad), detail_of(&squad, "skipped"));
        assert!(ended.is_some(), "{:?}", told(&squad));
        if entry {
            assert_eq!(most_inside, 2, "both went into the room after the bang");
        } else {
            assert!(!told(&squad).iter().any(|(s, _)| s == "ClearRoom"));
            assert_eq!(most_inside, 0, "the original's order ends with the bang");
        }
        assert_eq!(squad.order(), Order::Follow, "then the team follows the player again");
    }
}

#[test]
fn a_step_not_understood_is_skipped_so_the_plan_goes_on() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -300.0), &[Step::Other("Surrender 1 2 3".into()), mv(-300.0, -200.0)]);
    go(&mut sim, &mut squad, 5.0);
    assert!(flat(lead(&sim, &squad.others[0]), [-300.0, 0.0, -200.0]) < 120.0);
}

/// Where the crosshair looks down at the floor ahead of the player, as the smart command's test does
fn floor_ahead() -> (f32, f32) {
    (0.0, -(0.6f32).asin().to_degrees())
}

#[test]
fn room_orders_put_their_step_at_the_front_of_the_queue_in_front_of_the_plan() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[mv(300.0, 300.0), mv(300.0, 0.0)], true);
    arm_team(&mut sim, &squad);
    let plan: Vec<Step> = squad.team.queue.iter().map(|q| q.step.clone()).collect();
    assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::TeamFlash, Some(floor_ahead()), None), "Team: Flashbang Room");
    let front = &squad.team.queue[0];
    assert!(front.order && matches!(front.step, Step::GrenadeRoom { grenade: Grenade::Flashbang, at, .. } if at[2] > -300.0), "{front:?}");
    assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::TeamFrag, Some(floor_ahead()), None), "Team: Frag Room");
    assert!(matches!(squad.team.queue[0].step, Step::GrenadeRoom { grenade: Grenade::FragGrenade, .. }));
    assert!(matches!(squad.team.queue[1].step, Step::GrenadeRoom { grenade: Grenade::Flashbang, .. }), "the earlier order is next");
    assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::TeamSnipe, Some(floor_ahead()), None), "Team: Snipe");
    assert!(matches!(squad.team.queue[0].step, Step::Snipe { code: -1, .. }));
    assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::TeamCover, Some(floor_ahead()), None), "Team: Cover");
    assert!(matches!(squad.team.queue[0].step, Step::Cover { code: -1, .. }));
    assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::TeamDefend, Some(floor_ahead()), None), "Team: Defend");
    assert!(matches!(squad.team.queue[0].step, Step::Defend { code: -1, .. }));
    // The plan's own steps wait behind all of them
    let behind: Vec<Step> = squad.team.queue.iter().skip(5).map(|q| q.step.clone()).collect();
    assert_eq!(behind, plan);
    assert!(squad.team.queue.iter().take(5).all(|q| q.order));
    // No door where the player looks: refused, nothing queued
    assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::TeamBreach, Some(floor_ahead()), None), "No door");
    assert_eq!(squad.team.queue.len(), 5 + plan.len());
    add_door(&mut sim, [0.0, 0.0, 100.0]);
    assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::TeamBreach, Some((0.0, 0.0)), None), "Team: Breach Door");
    assert!(matches!(squad.team.queue[0].step, Step::BreachDoor { .. }));
}

#[test]
fn a_room_order_interrupts_the_plan_step_and_the_plan_resumes_after_it() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[mv(300.0, 300.0)], false);
    go(&mut sim, &mut squad, 1.0);
    assert!(matches!(squad.team.current(), Some(Step::MoveTo { .. })));
    squad.command_aimed(&mut sim, HUMAN, Command::TeamDefend, Some(floor_ahead()), None);
    assert!(squad.team.current().is_none(), "the step under way went back behind the order");
    assert_eq!(squad.team.queue.len(), 2);
    assert!(squad.team.queue[0].order && !squad.team.queue[1].order);
}

#[test]
fn an_ordered_room_step_is_carried_out_by_a_teammate_and_the_team_follows_the_player_again() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[mv(300.0, 300.0)], true);
    let slots: Vec<usize> = squad.members.iter().map(|m| m.slot).collect();
    carry(&mut sim, slots[1], GrenadeDef::flashbang(), 1);
    // The original's order: no room clear after it
    squad.room_entry = false;
    add_wide_door(&mut sim, 100.0);
    assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::TeamFlash, Some(floor_ahead()), None), "Team: Flashbang Room");
    let events = go(&mut sim, &mut squad, 20.0);
    assert_eq!(events.iter().filter(|e| matches!(e, Event::Flash { .. })).count(), 1, "{:?}", detail_of(&squad, "skipped"));
    assert_eq!(sim.players[slots[1]].grenades_left, 0);
    assert_eq!(squad.order(), Order::Follow);
    assert!(squad.team.current().is_none());
    assert_eq!(squad.team.queue.len(), 1, "the plan's own step still waits: the team follows the player");
    assert!(told(&squad).contains(&("GrenadeRoom".to_string(), "ordered")));
}

#[test]
fn an_ordered_post_is_held_until_any_go_code_and_a_squad_order_cancels_it() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    squad.command_aimed(&mut sim, HUMAN, Command::TeamDefend, Some(floor_ahead()), None);
    go(&mut sim, &mut squad, 10.0);
    assert!(matches!(squad.team.current(), Some(Step::Defend { .. })));
    squad.give_go_code(&sim, 2);
    go(&mut sim, &mut squad, 1.0);
    assert!(squad.team.current().is_none());
    assert_eq!(squad.order(), Order::Follow);
    // A new order, and then "fall in" drops it
    squad.command_aimed(&mut sim, HUMAN, Command::TeamDefend, Some(floor_ahead()), None);
    go(&mut sim, &mut squad, 1.0);
    squad.command(&mut sim, HUMAN, Command::Regroup);
    assert!(squad.team.current().is_none() && squad.team.queue.is_empty());
    go(&mut sim, &mut squad, 1.0);
    assert_eq!(squad.order(), Order::Follow);
}

#[test]
fn the_mode_and_speed_cycle_with_one_second_between_changes_for_both() {
    let (mut sim, mut squad) = room(1);
    assert_eq!(squad.cycle_mode(0.0), "Mode: INFILTRATE");
    assert_eq!(squad.cycle_mode(0.5), "Wait");
    assert_eq!(squad.cycle_speed(0.99, false), "Wait", "the one hold-off is for both");
    assert_eq!(squad.mode(), RoeMode::SilentEngage);
    assert_eq!(squad.cycle_mode(1.0), "Mode: RECON");
    assert_eq!(squad.cycle_mode(2.0), "Mode: ESCORT");
    assert_eq!(squad.cycle_mode(3.0), "Mode: ASSAULT");
    assert_eq!(squad.cycle_speed(4.0, false), "Speed: CAUTIOUS");
    assert_eq!(squad.cycle_speed(5.0, false), "Speed: BLITZ");
    assert_eq!(squad.cycle_speed(6.0, false), "Speed: NORMAL");
    // Through the command, with the game's clock
    let t = sim.time;
    squad.roe_ready = 0.0;
    squad.command(&mut sim, HUMAN, Command::TeamRoe);
    assert_eq!((squad.mode(), sim.players[HUMAN].message.0.as_str()), (RoeMode::SilentEngage, "Mode: INFILTRATE"));
    squad.command(&mut sim, HUMAN, Command::TeamSpeed);
    assert_eq!((squad.speed(), sim.players[HUMAN].message.0.as_str()), (RoeSpeed::Normal, "Wait"), "at {t}");
    go(&mut sim, &mut squad, 1.1);
    squad.command(&mut sim, HUMAN, Command::TeamSpeed);
    assert_eq!(squad.speed(), RoeSpeed::Cautious);
}

#[test]
fn a_team_on_recon_holds_its_fire_until_it_is_fired_upon_and_one_on_assault_does_not() {
    // Opening ROE words apply at once, so the mode is set from the start. Returns the shots in
    // six seconds, and in the two after the team is hurt.
    let fires = |mode: RoeMode| {
        let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[Step::Mode(mode), Step::WaitFor { code: 0 }]);
        sim.npcs.push(terrorist_at([300.0, 0.0, -200.0]));
        let slot = squad.others[0].members[0].slot;
        let shots = |sim: &mut Sim, squad: &mut Squad, secs: f32| {
            let mut n = 0;
            for _ in 0..(secs / TICK) as usize {
                let input = stand(sim);
                n += squad.tick(sim, HUMAN, input).iter().filter(|e| matches!(e, Event::Shot { player, .. } if *player == slot)).count();
            }
            n
        };
        let calm = shots(&mut sim, &mut squad, 6.0);
        sim.players[slot].hp -= 1.0;
        let hurt = shots(&mut sim, &mut squad, 2.0);
        (calm, hurt)
    };
    let (calm, _) = fires(RoeMode::Engage);
    assert!(calm > 0);
    let (calm, _) = fires(RoeMode::SilentEngage);
    assert!(calm > 0, "infiltrate fires as assault does: no silent weapons are modelled");
    let (calm, hurt) = fires(RoeMode::Recon);
    assert_eq!(calm, 0, "it fired while not fired upon");
    assert!(hurt > 0, "and it did not return fire once it was hurt");
}

// A man stops his plan for a terrorist only when his team's rules let him shoot: on recon he sees him and walks on
#[test]
fn a_team_on_recon_walks_its_plan_past_a_terrorist_it_may_not_shoot() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[Step::Mode(RoeMode::Recon), mv(-300.0, 300.0)]);
    sim.original_brain = true;
    sim.npcs.push(blind_terrorist_at([300.0, 0.0, 200.0]));
    let mut seen = false;
    for _ in 0..(12.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        seen |= squad.others[0].members[0].target.is_some();
    }
    assert!(seen, "he never saw the terrorist");
    assert!(flat(lead(&sim, &squad.others[0]), [-300.0, 0.0, 300.0]) < 120.0, "he stands at {:?}", lead(&sim, &squad.others[0]));
}

#[test]
fn the_hold_flag_stops_a_team_where_it_is_and_clearing_it_lets_its_plan_go_on() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[mv(-300.0, 300.0)]);
    go(&mut sim, &mut squad, 1.0);
    assert!(squad.hold_team(1, true));
    let held = lead(&sim, &squad.others[0]);
    go(&mut sim, &mut squad, 4.0);
    assert!(flat(lead(&sim, &squad.others[0]), held) < 40.0);
    assert_eq!(squad.others[0].line(&sim, None).action, "HOLDING");
    assert!(squad.hold_team(1, false));
    go(&mut sim, &mut squad, 8.0);
    assert!(flat(lead(&sim, &squad.others[0]), [-300.0, 0.0, 300.0]) < 120.0);
}

#[test]
fn the_players_team_holds_with_the_squad_command_and_the_flag_shows() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    assert!(!squad.holding());
    squad.command(&mut sim, HUMAN, Command::Hold);
    assert!(squad.holding());
    squad.command(&mut sim, HUMAN, Command::Hold);
    assert!(!squad.holding());
}

#[test]
fn the_follow_toggle_lets_the_players_team_run_its_plan_and_back() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[mv(300.0, 300.0)], true);
    go(&mut sim, &mut squad, 5.0);
    let first = squad.members[0].slot;
    assert!(flat(sim.players[first].player.pos, [300.0, 0.0, 300.0]) > 300.0, "it keeps to the player");
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamFollow), "Team: Run plan");
    go(&mut sim, &mut squad, 12.0);
    assert!(flat(sim.players[first].player.pos, [300.0, 0.0, 300.0]) < 120.0, "{:?}", sim.players[first].player.pos);
    assert!(squad.team.queue.is_empty());
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamFollow), "Team: Follow");
    go(&mut sim, &mut squad, 12.0);
    assert!(flat(sim.players[first].player.pos, sim.players[HUMAN].player.pos) < 400.0);
}

#[test]
fn a_skip_makes_a_team_running_its_plan_give_up_the_point_and_its_wait_and_go_to_the_next() {
    let steps = [mv(0.0, 200.0), Step::WaitFor { code: 0 }, mv(300.0, 200.0), mv(300.0, 400.0)];
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &steps, false);
    go(&mut sim, &mut squad, 1.0);
    let first = squad.members[0].slot;
    assert_eq!(squad.team.current_point().map(|p| p.step), Some(0));
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSkip), "Waypoint skipped");
    // The point and the wait that is its action are gone: the point being gone to is the next move
    assert_eq!(squad.team.current_point().map(|p| p.at), Some([300.0, 0.0, 200.0]));
    assert_eq!(squad.team.queue.len(), 2);
    go(&mut sim, &mut squad, 12.0);
    assert!(flat(sim.players[first].player.pos, [300.0, 0.0, 400.0]) < 120.0, "{:?}", sim.players[first].player.pos);
    // Past the last point there is none to skip, and it is refused
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSkip), "No waypoint");
}

#[test]
fn a_skip_keeps_the_players_own_orders_and_drops_only_the_plans_steps() {
    let (mut sim, mut squad) = room(0);
    squad.set_plan(0, &[mv(0.0, 200.0), mv(100.0, 200.0), mv(200.0, 200.0)], false);
    squad.team.queue.push_front(Queued { step: mv(50.0, 50.0), order: true, search: false });
    assert!(squad.skip_waypoint());
    let left: Vec<bool> = squad.team.queue.iter().map(|q| q.order).collect();
    assert_eq!(left, [true, false, false], "one plan step gone, the order kept");
}

#[test]
fn a_skip_while_the_team_follows_the_player_moves_the_plan_on() {
    // A team the AI takes over later (watch mode, the
    // player's death) does not walk back to the point he skipped
    let (mut sim, mut squad) = room(0);
    squad.set_plan(0, &[mv(0.0, 200.0), mv(100.0, 200.0)], true);
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSkip), "Waypoint skipped");
    assert_eq!(squad.team.queue.len(), 1);
    // No plan, no point to skip
    squad.set_plan(0, &[], true);
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSkip), "No waypoint");
}

#[test]
fn switching_team_puts_the_player_in_the_next_teams_leader_and_back_by_previous() {
    let (mut sim, mut squad) = two_teams(1, 2, (200.0, 0.0), &[Step::WaitFor { code: 0 }]);
    let mate = squad.members[0].slot;
    let (a, b) = (squad.others[0].members[0].slot, squad.others[0].members[1].slot);
    assert_eq!(squad.switch_team(&mut sim, HUMAN, 1), Some(a));
    assert_eq!(squad.team.number, 1, "the player's team is team 1 now");
    assert!(squad.team.follow && squad.members.iter().map(|m| m.slot).collect::<Vec<_>>() == [b]);
    // Team 0 is now the AI team: the old player and the mate, running its plan
    let old = &squad.others[0];
    assert_eq!(old.team.number, 0);
    assert!(!old.team.follow);
    assert!(old.members.iter().any(|m| m.slot == HUMAN) && old.members.iter().any(|m| m.slot == mate));
    assert!(squad.events.iter().any(|e| matches!(e, AiEvent::Takeover { from: HUMAN, to, why: "team", .. } if *to == a)));
    // Going to the previous team comes back to the first's leader
    let back = squad.switch_team(&mut sim, a, -1);
    assert_eq!(squad.team.number, 0);
    assert!(back.is_some() && back != Some(a));
    assert_eq!(squad.others[0].team.number, 1);
    assert!(squad.others[0].members.iter().any(|m| m.slot == a));
}

#[test]
fn switching_team_skips_a_team_with_no_one_on_their_feet_and_does_nothing_with_one_team() {
    let (mut sim, mut squad) = room(1);
    assert_eq!(squad.switch_team(&mut sim, HUMAN, 1), None);
    let (mut sim, mut squad) = two_teams(0, 1, (200.0, 0.0), &[]);
    let slot = squad.others[0].members[0].slot;
    sim.players[slot].hp = 0.0;
    sim.players[slot].respawn_at = Some(1e9);
    assert_eq!(squad.switch_team(&mut sim, HUMAN, 1), None);
}

#[test]
fn takeover_on_death_stays_in_the_players_own_team_when_there_are_others() {
    let (mut sim, mut squad) = two_teams(1, 2, (200.0, 0.0), &[Step::WaitFor { code: 0 }]);
    let mate = squad.members[0].slot;
    sim.players[HUMAN].hp = 0.0;
    sim.players[HUMAN].respawn_at = Some(1e9);
    assert_eq!(squad.hand_over(&mut sim, HUMAN), Some(mate));
}

/// Player `slot` is put down now, as a hit does it
fn put_down(sim: &mut Sim, slot: usize) {
    sim.god = false;
    sim.strike_dead(slot);
    assert!(!alive(sim, slot));
}

/// By the deaths' rule the player leaves a fallen man only after more than 4 seconds; the next man after him in the team is
/// taken, then the next team's leader, and with no one up the view stays. The squad-next key does the same while he is down.
#[test]
fn a_fallen_man_is_left_after_four_seconds_for_the_next_man_up_the_team() {
    for by_key in [false, true] {
        let (mut sim, mut squad) = two_teams(2, 2, (200.0, 0.0), &[Step::WaitFor { code: 0 }]);
        sim.rainbow_deaths = true;
        let mates: Vec<usize> = squad.members.iter().map(|m| m.slot).collect();
        let (a, b) = (squad.others[0].members[0].slot, squad.others[0].members[1].slot);
        let go_on = |sim: &mut Sim, squad: &mut Squad, me: usize| if by_key { squad.switch(sim, me) } else { squad.hand_over(sim, me) };
        put_down(&mut sim, HUMAN);
        let down = sim.time;
        assert_eq!(go_on(&mut sim, &mut squad, HUMAN), None);
        sim.time = down + 4.0;
        assert_eq!((go_on(&mut sim, &mut squad, HUMAN), squad.switch_team(&mut sim, HUMAN, 1), squad.switch_team(&mut sim, HUMAN, -1)), (None, None, None), "4 seconds are not more than 4");
        sim.time = down + 4.1;
        assert_eq!(go_on(&mut sim, &mut squad, HUMAN), Some(mates[0]));
        put_down(&mut sim, mates[0]);
        sim.time += 4.1;
        assert_eq!(go_on(&mut sim, &mut squad, mates[0]), Some(mates[1]));
        put_down(&mut sim, mates[1]);
        sim.time += 4.1;
        assert_eq!(go_on(&mut sim, &mut squad, mates[1]), Some(a), "the next team's leader");
        put_down(&mut sim, a);
        put_down(&mut sim, b);
        sim.time += 60.0;
        assert_eq!(go_on(&mut sim, &mut squad, a), None);
    }
}

/// The team keys wait the same 4 seconds while he is down, and an older recording's do not
#[test]
fn the_team_keys_wait_for_a_fallen_man_too() {
    for rule in [false, true] {
        let (mut sim, mut squad) = two_teams(1, 2, (200.0, 0.0), &[Step::WaitFor { code: 0 }]);
        sim.rainbow_deaths = rule;
        let a = squad.others[0].members[0].slot;
        put_down(&mut sim, HUMAN);
        let at_once = squad.switch_team(&mut sim, HUMAN, 1);
        assert_eq!(at_once, if rule { None } else { Some(a) });
        if rule {
            sim.time += 4.1;
            assert_eq!(squad.switch_team(&mut sim, HUMAN, 1), Some(a));
        }
    }
}

/// Watching, the view goes on 3 seconds after the man watched went down: to the next of his team, round its end, then to the
/// next team's leader; no one is taken over, and with no one up it stays
#[test]
fn the_view_leaves_a_fallen_man_it_watches_after_three_seconds() {
    let (mut sim, mut squad) = two_teams(1, 2, (200.0, 0.0), &[Step::WaitFor { code: 0 }]);
    sim.rainbow_deaths = true;
    let mate = squad.members[0].slot;
    let (a, b) = (squad.others[0].members[0].slot, squad.others[0].members[1].slot);
    assert_eq!(squad.watch_on(&sim, HUMAN), None);
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    assert_eq!(squad.watch_on(&sim, HUMAN), None, "he stands");
    put_down(&mut sim, b);
    sim.time += 2.9;
    assert_eq!(squad.watch_on(&sim, b), None);
    sim.time += 0.2;
    assert_eq!(squad.watch_on(&sim, b), Some(a), "round the end of his team");
    sim.rainbow_deaths = false;
    assert_eq!(squad.watch_on(&sim, b), None, "an older scene's view stays");
    sim.rainbow_deaths = true;
    put_down(&mut sim, a);
    sim.time += 3.1;
    assert_eq!(squad.watch_on(&sim, a), Some(HUMAN), "the next team's leader");
    for s in [HUMAN, mate] {
        put_down(&mut sim, s);
    }
    sim.time += 3.1;
    assert_eq!(squad.watch_on(&sim, a), None);
    assert!(squad.observing());
}

/// Who is watched next goes by the team's file as it stands, not by the slots of its men
#[test]
fn watching_goes_on_down_the_teams_file_in_whatever_order_it_is() {
    let (mut sim, mut squad) = two_teams(1, 3, (200.0, 0.0), &[Step::WaitFor { code: 0 }]);
    sim.rainbow_deaths = true;
    squad.observe(&mut sim, HUMAN);
    let file = squad.others.iter_mut().find(|t| t.members.len() == 3).unwrap();
    file.members.swap(0, 1);
    let [second, first, third] = [0, 1, 2].map(|k| file.members[k].slot);
    assert!(first < second && second < third);
    put_down(&mut sim, second);
    sim.time += 3.1;
    assert_eq!(squad.watch_on(&sim, second), Some(first), "the next in the file");
    put_down(&mut sim, first);
    sim.time += 3.1;
    assert_eq!(squad.watch_on(&sim, first), Some(third));
    assert_eq!(squad.watch_on(&sim, second), Some(third));
}

#[test]
fn when_the_last_of_the_players_team_falls_control_passes_to_the_next_team_with_someone_up() {
    let (mut sim, mut squad) = two_teams(1, 2, (200.0, 0.0), &[Step::WaitFor { code: 0 }]);
    let mate = squad.members[0].slot;
    let (a, b) = (squad.others[0].members[0].slot, squad.others[0].members[1].slot);
    for s in [HUMAN, mate] {
        sim.players[s].hp = 0.0;
        sim.players[s].respawn_at = Some(1e9);
    }
    let to = squad.hand_over(&mut sim, HUMAN).expect("the other team's leader takes over");
    assert_eq!(to, a);
    assert!(matches!(squad.events.last(), Some(AiEvent::Takeover { why: "death", .. })));
    assert_eq!(squad.team.number, 1, "the player's team is the other one now");
    assert!(squad.members.iter().map(|m| m.slot).collect::<Vec<_>>() == [b]);
    // With no one up in any team, no one takes over
    for s in [a, b] {
        sim.players[s].hp = 0.0;
        sim.players[s].respawn_at = Some(1e9);
    }
    assert_eq!(squad.hand_over(&mut sim, a), None);
}

#[test]
fn the_status_report_has_a_line_for_each_team_with_its_step_the_members_up_and_the_rules() {
    let (mut sim, mut squad) = two_teams(1, 2, (-300.0, -200.0), &[mv(-300.0, 100.0), Step::WaitFor { code: 1 }]);
    go(&mut sim, &mut squad, 8.0);
    let lines = squad.report(&sim, HUMAN);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0], "BLUE: ASSAULTING, 2/2 up, ASSAULT/NORMAL");
    assert_eq!(lines[1], "RED: WAIT-B, 2/2 up, ASSAULT/NORMAL");
    squad.command(&mut sim, HUMAN, Command::TeamStatus);
    assert_eq!(sim.players[HUMAN].message.0, lines[0]);
    // A member down shows
    let slot = squad.others[0].members[0].slot;
    sim.players[slot].hp = 0.0;
    sim.players[slot].respawn_at = Some(1e9);
    assert_eq!(squad.report(&sim, HUMAN)[1], "RED: WAIT-B, 1/2 up, ASSAULT/NORMAL");
}

#[test]
fn the_team_lines_name_each_teams_current_step() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[mv(-300.0, 100.0), Step::WaitFor { code: 2 }]);
    go(&mut sim, &mut squad, 0.5);
    assert_eq!(squad.team_lines(&sim, HUMAN)[1].step, "MoveTo");
    go(&mut sim, &mut squad, 8.0);
    assert_eq!(squad.team_lines(&sim, HUMAN)[1].step, "WaitFor");
    assert_eq!(squad.team_lines(&sim, HUMAN)[0].step, "follow");
}

/// What the team said to `command`, as the lines and the word the HUD shows
fn answered(sim: &mut Sim, squad: &mut Squad, command: Command) -> (Vec<Line>, Option<String>) {
    squad.take_said();
    squad.command_aimed(sim, HUMAN, command, Some(floor_ahead()), None);
    let lines = squad.take_said().iter().map(|s| s.line).collect();
    (lines, squad.order_caption(sim.time).map(str::to_string))
}

#[test]
fn each_team_command_says_its_own_voice_line_and_shows_the_originals_word() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    arm_team(&mut sim, &squad);
    let cases = [
        (Command::TeamFlash, Line::Flash, "FLASHBANG ROOM"),
        (Command::TeamFrag, Line::Frag, "FRAG ROOM"),
        (Command::TeamSnipe, Line::Snipe, "SNIPE"),
        (Command::TeamCover, Line::Cover, "COVER"),
        (Command::TeamDefend, Line::Defend, "DEFEND"),
        (Command::GoCode(0), Line::GoCode(0), "GO CODE ALPHA"),
        (Command::GoCode(1), Line::GoCode(1), "GO CODE BRAVO"),
        (Command::GoCode(2), Line::GoCode(2), "GO CODE CHARLIE"),
        (Command::GoCode(3), Line::GoCode(3), "GO CODE DELTA"),
        (Command::TeamStatus, Line::Status, "STATUS REPORT"),
        (Command::Hold, Line::Hold, "ALL HOLD"),
        (Command::Hold, Line::Proceed, "ALL PROCEED"),
        (Command::TeamFollow, Line::Go, "RUN PLAN"),
        (Command::TeamFollow, Line::Follow, "FOLLOW ME"),
        (Command::FallIn, Line::Regroup, "FALL IN"),
        (Command::TeamSniperControl, Line::SnipersFire, "SNIPERS FIRE"),
        (Command::TeamSniperControl, Line::SnipersHold, "SNIPERS HOLD"),
        (Command::TeamHoldControl, Line::Kind(voice::kind_of("alhld").unwrap()), "HOLD CONTROL: ON"),
        (Command::TeamHoldControl, Line::Kind(voice::kind_of("algo").unwrap()), "HOLD CONTROL: OFF"),
    ];
    for (command, line, word) in cases {
        let (said, shown) = answered(&mut sim, &mut squad, command);
        assert_eq!(said, [line], "{command:?}");
        assert_eq!(shown.as_deref(), Some(word), "{command:?}");
    }
    // The mode and speed are acknowledged (roger, acknowledged or check), and the one-second hold-off says nothing
    squad.roe_ready = 0.0;
    let (said, shown) = answered(&mut sim, &mut squad, Command::TeamRoe);
    assert!(matches!(said[..], [Line::Kind(voice::K_ROGER | voice::K_ACK | voice::K_CHECK)]), "{said:?}");
    assert_eq!(shown.as_deref(), Some("ROE MODE: INFILTRATE"));
    let (said, shown) = answered(&mut sim, &mut squad, Command::TeamSpeed);
    assert_eq!((said, shown.as_deref()), (vec![], Some("ROE MODE: INFILTRATE")), "nothing new was said or shown");
    // The word goes when its time is up
    assert!(squad.order_caption(sim.time + ORDER_SHOWN + 0.1).is_none());
}

#[test]
fn the_hold_and_sniper_control_flags_flip() {
    let (mut sim, mut squad) = room(1);
    assert!(!squad.hold_control() && squad.snipers_hold());
    squad.command(&mut sim, HUMAN, Command::TeamHoldControl);
    squad.command(&mut sim, HUMAN, Command::TeamSniperControl);
    assert!(squad.hold_control() && !squad.snipers_hold());
    squad.command(&mut sim, HUMAN, Command::TeamSniperControl);
    assert!(squad.hold_control() && squad.snipers_hold());
}

#[test]
fn the_breach_order_says_its_line_and_a_refused_order_says_cant() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    // No door where the player looks: refused, and the leader says "can't"
    let (said, shown) = answered(&mut sim, &mut squad, Command::TeamBreach);
    assert_eq!((said, shown.as_deref()), (vec![Line::Cant], Some("CAN'T DO THAT")));
    assert!(squad.team.queue.is_empty());
    add_door(&mut sim, [0.0, 0.0, 100.0]);
    arm_team(&mut sim, &squad);
    squad.take_said();
    squad.command_aimed(&mut sim, HUMAN, Command::TeamBreach, Some((0.0, 0.0)), None);
    assert_eq!(squad.take_said().iter().map(|s| s.line).collect::<Vec<_>>(), [Line::Breach]);
    assert_eq!(squad.order_caption(sim.time), Some("BREACH DOOR"));
    // With no one left alive to send, there is no going anywhere: refused the same way
    sim.god = false;
    for slot in squad.members.iter().map(|m| m.slot).collect::<Vec<_>>() {
        sim.strike_dead(slot);
    }
    squad.take_said();
    squad.command(&mut sim, HUMAN, Command::Go);
    assert_eq!(squad.take_said().iter().map(|s| s.line).collect::<Vec<_>>(), [Line::Cant]);
}

#[test]
fn the_leader_of_the_team_that_obeys_speaks_and_a_woman_in_her_own_voice() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    let leader = squad.members[0].slot;
    squad.command(&mut sim, HUMAN, Command::GoCode(1));
    let said = squad.take_said();
    assert_eq!(said[0].speaker, HUMAN, "a go code is the player's own call, as the original's");
    // The order lines are the player's own too: his voice, not the teammate's who carries it out
    squad.set_sex(leader, crate::actor::Sex::Female);
    squad.command(&mut sim, HUMAN, Command::TeamFrag);
    let said = squad.take_said();
    assert!(said.iter().all(|s| s.line != Line::Frag || s.speaker == HUMAN), "{:?}", said.iter().map(|s| (s.line, s.speaker)).collect::<Vec<_>>());
    squad.set_sex(leader, crate::actor::Sex::Male);
    assert_eq!(squad.sex_of(leader), crate::actor::Sex::Male, "a man's voice unless it is known");
    squad.set_sex(leader, crate::actor::Sex::Female);
    assert_eq!(squad.sex_of(leader), crate::actor::Sex::Female);
    // The sim is told too
    sim.fear_and_stealth = true;
    squad.tick(&mut sim, HUMAN, Input::default());
    assert!(sim.players[leader].female && !sim.players[HUMAN].female);
    // The frag step that order began has said it cannot: no one carries one
    squad.take_said();
    // With no one on their feet the player's own operative says the refusal
    for m in 0..squad.members.len() {
        sim.players[squad.members[m].slot].hp = 0.0;
    }
    squad.command(&mut sim, HUMAN, Command::TeamFlash);
    assert_eq!(squad.take_said().iter().map(|s| (s.line, s.speaker)).collect::<Vec<_>>(), [(Line::Cant, HUMAN)]);
}

#[test]
fn the_team_commands_have_console_words_and_names_that_round_trip() {
    for (word, c) in [("flash", Command::TeamFlash), ("frag", Command::TeamFrag), ("breach", Command::TeamBreach), ("snipe", Command::TeamSnipe), ("cover", Command::TeamCover),
        ("defend", Command::TeamDefend), ("follow", Command::TeamFollow), ("roe", Command::TeamRoe), ("speed", Command::TeamSpeed), ("prev", Command::TeamPrev),
        ("next", Command::TeamNext), ("status", Command::TeamStatus), ("hold", Command::Hold), ("skip", Command::TeamSkip)] {
        assert_eq!(Command::of_team(word), Some(c), "{word}");
        assert_eq!(Command::from_name(c.name()), Some(c), "{word}");
    }
    for (word, n) in [("a", 0), ("b", 1), ("c", 2), ("d", 3), ("alpha", 0), ("Delta", 3)] {
        assert_eq!(Command::of_go_code(word), Some(Command::GoCode(n)));
        assert_eq!(Command::from_name(Command::GoCode(n).name()), Some(Command::GoCode(n)));
    }
    assert_eq!(Command::of_team("sideways"), None);
    assert_eq!(Command::TeamFlash.line(), "team flash");
    assert_eq!(Command::GoCode(2).line(), "gocode c");
}

#[test]
fn the_look_the_throw_is_aimed_with_points_the_way_of_the_world_vector() {
    // The sim throws along the look's forward with the map's z flipped: aiming by yaw_of must agree
    for d in [[100.0, 0.0, 50.0], [-30.0, 0.0, 200.0], [0.0, 0.0, -100.0], [-80.0, 0.0, -80.0]] {
        let f = movement::forward(yaw_of(d), 0.0);
        let v = [f[0], f[1], -f[2]];
        let n = length(d);
        assert!(dist3(v, d.map(|c| c / n)) < 0.01, "{d:?} -> {v:?}");
    }
}

/// The campaign's first mission with its plan: four teams, the player's and three more. Everything
/// as a session sets it up (see `Session::enlist_team`): the data is needed.
/// The teams start side by side at their first place, as before the start in file (the tests that
/// use it were written so).
fn cl01_plan() -> Option<(Sim, Squad, crate::plan::Start)> {
    cl01_plan_with(crate::plan::StartRule::Before)
}

/// `cl01_plan` with the teams started as a live game starts them now (`StartRule::live`): each in
/// file behind its start point, facing its heading, a spot in another room passed over. For the
/// plan's later rules to build on.
fn cl01_plan_in_file() -> Option<(Sim, Squad, crate::plan::Start)> {
    cl01_plan_with(crate::plan::StartRule::live(7))
}

fn cl01_plan_with(rule: crate::plan::StartRule) -> Option<(Sim, Squad, crate::plan::Start)> {
    let (mut sim, _) = level("cl01")?;
    let plan = crate::plan::read(Path::new("data/plan/cl01_hrc.pln")).ok()?;
    let start = plan.start(rule)?;
    sim.npcs.retain(|n| n.mind.is_none());
    let in_file = !start.file.is_empty();
    // Side by side the start had no room test; in file a spot in another room is passed over
    let room_of = |p: V3| if in_file { sim.room_with_floor(p) } else { None };
    let spot = |p: V3| [p[0], sim.world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]), p[2]];
    let starts: Vec<V3> = start.teams.iter().map(|t| spot(t.at)).collect();
    let spots = start.spots(room_of);
    let teams: Vec<Vec<V3>> = start.teams.iter().map(|t| t.spots(room_of)).collect();
    let me = spot(spots[start.place]);
    sim.players[HUMAN].player = Player::new(me);
    sim.players[HUMAN].look.0 = crate::sim::quantize(start.yaw);
    let mut squad = Squad::new(Some(Navigation::for_squad_from(&sim, "data/map/cl01/cl01.map", &starts)));
    let others: Vec<V3> = spots.into_iter().enumerate().filter(|(k, _)| *k != start.place).map(|(_, p)| p).collect();
    let mates = squad.enlist_at(&mut sim, HUMAN, &others, start.mates.len());
    if in_file {
        for slot in mates {
            sim.players[slot].look.0 = crate::sim::quantize(start.yaw);
        }
    }
    let own = start.teams.iter().find(|t| t.number == start.team)?;
    squad.set_plan(own.number, &own.orders, true);
    for (plan, spots) in start.teams.iter().zip(&teams).filter(|(t, _)| t.number != start.team) {
        let mut team = squad.sibling();
        team.raise_team(&mut sim, spots, plan.yaw);
        team.set_plan(plan.number, &plan.orders, false);
        squad.add_team(team);
    }
    Some((sim, squad, start))
}

#[test]
fn the_file_start_fixture_puts_each_cl01_team_in_file_behind_its_point_facing_plus_z() {
    let Some((sim, squad, start)) = cl01_plan_in_file() else { return };
    assert_eq!(squad.teams().count(), 4);
    for (team, plan) in squad.teams().skip(1).zip(start.teams.iter().filter(|t| t.number != start.team)) {
        let at: Vec<V3> = team.members().iter().map(|m| sim.players[m.slot].player.pos).collect();
        // The leader on the point, the second 80 behind along -z; all facing +z
        assert!(flat(at[0], plan.at) < 1.0 && flat(at[1], [plan.at[0], 0.0, plan.at[2] - 80.0]) < 1.0, "team {}: {at:?}", plan.number);
        assert!(team.members().iter().all(|m| sim.players[m.slot].look.0 == 0));
    }
    assert!(flat(sim.players[HUMAN].player.pos, start.at) < 1.0, "the player leads, on his point");
}

#[test]
fn on_cl01_a_team_walks_its_plan_to_a_wait_and_goes_on_only_when_the_code_is_given() {
    let Some((mut sim, mut squad, _)) = cl01_plan() else { return };
    assert_eq!(squad.teams().map(|t| t.team.number).collect::<Vec<_>>(), [0, 1, 2, 3]);
    // Teams 1 and 3 wait for Alpha; blitz makes the walk short
    for t in &mut squad.others {
        t.team.speed = RoeSpeed::Blitz;
    }
    let waits = |squad: &Squad| squad.others.iter().filter(|t| t.team.number != 2).map(|t| matches!(t.team.current(), Some(Step::WaitFor { code: 0 }))).collect::<Vec<_>>();
    let mut at = None;
    for _ in 0..(150.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if waits(&squad).iter().all(|w| *w) {
            at = Some(sim.time);
            break;
        }
    }
    let at = at.expect("teams 1 and 3 never came to their waits");
    println!("teams 1 and 3 were both at their waits {at:.0} s in");
    let stopped: Vec<V3> = squad.others.iter().map(|t| lead(&sim, t)).collect();
    go(&mut sim, &mut squad, 6.0);
    for (t, was) in squad.others.iter().zip(&stopped) {
        if t.team.number != 2 {
            assert!(flat(lead(&sim, t), *was) < 80.0, "team {} moved while waiting", t.team.number);
            assert!(matches!(t.team.current(), Some(Step::WaitFor { code: 0 })));
        }
    }
    squad.give_go_code(&sim, 0);
    go(&mut sim, &mut squad, 12.0);
    for t in squad.others.iter().filter(|t| t.team.number != 2) {
        assert!(!matches!(t.team.current(), Some(Step::WaitFor { .. })), "team {} is still waiting {} s on", t.team.number, sim.time - at);
        assert!(t.team.finished > 0);
    }
    assert!(squad.others.iter().filter(|t| t.team.number != 2).any(|t| flat(lead(&sim, t), stopped[(t.team.number - 1) as usize]) > 100.0), "no team moved on");
}

/// What the order said: (returned text, voice lines, HUD word, queue length, logged why)
fn ordered(sim: &mut Sim, squad: &mut Squad, command: Command, aim: (f32, f32)) -> (&'static str, Vec<Line>, Option<String>, usize, String) {
    squad.take_said();
    let text = squad.command_aimed(sim, HUMAN, command, Some(aim), None);
    let said = squad.take_said().iter().map(|s| s.line).collect();
    let why = squad.events.iter().rev().find_map(|e| match e {
        AiEvent::Order { why, .. } => Some(why.clone()),
        _ => None,
    });
    (text, said, squad.order_caption(sim.time).map(str::to_string), squad.team.queue.len(), why.unwrap_or_default())
}

#[test]
fn flash_and_frag_orders_are_given_whatever_the_team_carries_and_the_step_is_skipped_without_one() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    add_wide_door(&mut sim, 100.0);
    // The default loadout is frag grenades only: the flash order is still given, as in the original
    let (text, said, word, queued, _) = ordered(&mut sim, &mut squad, Command::TeamFlash, floor_ahead());
    assert_eq!((text, said, word.as_deref(), queued), ("Team: Flashbang Room", vec![Line::Flash], Some("FLASHBANG ROOM"), 1));
    let events = go(&mut sim, &mut squad, 10.0);
    assert_eq!(events.iter().filter(|e| matches!(e, Event::Flash { .. })).count(), 0, "nothing to throw");
    assert!(detail_of(&squad, "skipped").iter().any(|d| d.contains("no one carries a flashbang")), "{:?}", detail_of(&squad, "skipped"));
    assert!(squad.team.current().is_none() && squad.team.queue.is_empty(), "the order is over; the team follows again");
    // No frag on the team either
    for m in 0..squad.members.len() {
        let s = squad.members[m].slot;
        sim.players[s].equip(&[]);
        sim.players[s].grenades_left = 0;
    }
    let (text, said, ..) = ordered(&mut sim, &mut squad, Command::TeamFrag, floor_ahead());
    assert_eq!((text, said), ("Team: Frag Room", vec![Line::Frag]));
}

#[test]
fn the_snipe_cover_and_defend_orders_need_no_item() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    for (command, text) in [(Command::TeamSnipe, "Team: Snipe"), (Command::TeamCover, "Team: Cover"), (Command::TeamDefend, "Team: Defend")] {
        assert_eq!(ordered(&mut sim, &mut squad, command, floor_ahead()).0, text);
    }
}

#[test]
fn the_current_point_is_the_running_steps_and_moves_on_with_the_plan() {
    let steps = [mv(300.0, 300.0), Step::WaitFor { code: 3 }, mv(300.0, 0.0), Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at: [0.0; 3] }, mv(0.0, 0.0)];
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &steps, false);
    // Before anything runs: the plan's first point
    let first = squad.team.current_point().unwrap();
    assert_eq!((first.at, first.step), ([300.0, 0.0, 300.0], 0));
    assert_eq!(first.action, Some(crate::waypoint::ActionWord::Wait(3)));
    go(&mut sim, &mut squad, 0.5);
    assert!(matches!(squad.team.current(), Some(Step::MoveTo { .. })));
    assert_eq!(squad.team.current_point().unwrap().step, 0, "the step under way gives the point");
    // A plan with nothing left to run has no point
    squad.set_plan(0, &[], false);
    assert_eq!(squad.team.current_point(), None);
    // A player's order at the head of the queue is not the plan
    squad.set_plan(0, &[mv(300.0, 300.0), mv(0.0, 300.0)], true);
    squad.team.queue.push_front(Queued { step: Step::Defend { at: [9.0; 3], code: 0 }, order: true, search: false });
    assert_eq!(squad.team.current_point().unwrap().at, [300.0, 0.0, 300.0]);
}

#[test]
fn on_cl01_the_players_team_has_57_steps_that_make_55_points_with_wait_alpha_on_the_twelfth() {
    let Some((_, squad, _)) = cl01_plan() else { return };
    // The plan file's team 0 has 57 steps after its rules of engagement; the steps that are the action
    // of the point before them (a wait, a grenade, an object) are not points of their own
    assert_eq!(squad.team.plan.len(), 57);
    let route = crate::waypoint::route(&squad.team.plan);
    assert_eq!(route.len(), 55);
    assert_eq!(route[11].action, Some(crate::waypoint::ActionWord::Wait(0)), "the wait after the twelfth point");
    assert_eq!(route.iter().filter(|p| p.action == Some(crate::waypoint::ActionWord::Wait(0))).count(), 1);
    // The step under way gives the point: at the start, the first
    assert_eq!(squad.team.current_point().map(|p| p.step), Some(0));
}

fn kinds(said: &[Said]) -> Vec<(Line, Option<Line>)> {
    said.iter().map(|s| (s.line, s.then)).collect()
}

#[test]
fn the_status_call_is_the_players_and_each_other_team_answers_in_turn_with_its_colour_and_what_it_does() {
    let (mut sim, mut squad) = two_teams(1, 2, (-300.0, -200.0), &[mv(-300.0, 100.0), Step::WaitFor { code: 1 }]);
    // A third team, green, that has nothing to do
    let mut t = squad.sibling();
    assert_eq!(t.raise_team(&mut sim, &[[-300.0, 0.0, 200.0], [-230.0, 0.0, 200.0]], 0.0).len(), 2);
    t.set_plan(2, &[], false);
    squad.add_team(t);
    go(&mut sim, &mut squad, 8.0);
    squad.take_said();
    squad.command(&mut sim, HUMAN, Command::TeamStatus);
    let said = squad.take_said();
    // The player says it (stat), then red, waiting for the go code, is in position, then green,
    // its plan done, is waiting: the player's own team does not answer itself
    assert_eq!(kinds(&said), [(Line::Status, None), (Line::Kind(voice::K_RED), Some(Line::Kind(voice::K_IN_POSITION))), (Line::Kind(voice::K_GREEN), Some(Line::Kind(voice::K_WAITING)))]);
    assert_eq!(said[0].speaker, HUMAN);
    assert_eq!(said[1].speaker, squad.others[0].members[0].slot, "the team's leader speaks");
    assert_eq!(said[2].speaker, squad.others[1].members[0].slot);
    assert!(said.iter().all(|s| s.due == 0.0), "they are lined up by the radio, not by the clock");
    assert!(!said[0].idle, "the status call is said at once");
    assert!(said[1..].iter().all(|s| s.idle), "each answer waits for an idle radio");
    // A team with no one up says nothing
    for slot in squad.others[1].members.iter().map(|m| m.slot).collect::<Vec<_>>() {
        sim.players[slot].hp = 0.0;
        sim.players[slot].respawn_at = Some(1e9);
    }
    squad.command(&mut sim, HUMAN, Command::TeamStatus);
    assert_eq!(squad.take_said().len(), 2, "stat and red only");
}

#[test]
fn a_team_holding_says_it_is_waiting_and_each_mode_has_its_word() {
    let mut line = TeamLine { number: 3, player: false, up: 2, total: 2, step: "hold".into(), action: "HOLDING".into(), caption: None, hold: None, mode: RoeMode::Engage, speed: RoeSpeed::Normal, left: 0, at: None };
    assert_eq!(state_kind(&line, None), Some(voice::K_WAITING));
    line.step = "follow".into();
    for (mode, kind) in [(RoeMode::Engage, voice::K_ASSAULTING), (RoeMode::SilentEngage, voice::K_INFILTRATING), (RoeMode::Recon, voice::K_RECON), (RoeMode::Escort, voice::K_ASSAULTING)] {
        line.mode = mode;
        assert_eq!(state_kind(&line, None), Some(kind));
    }
    for (step, kind) in [("Cover", voice::K_COVERING), ("Defend", voice::K_DEFENDING), ("Snipe", voice::K_SNIPING), ("WaitFor", voice::K_IN_POSITION), ("waiting", voice::K_WAITING)] {
        line.step = step.into();
        assert_eq!(state_kind(&line, None), Some(kind), "{step}");
    }
    line.step = "out".into();
    assert_eq!(state_kind(&line, None), None);
}

#[test]
fn hold_up_is_the_players_and_the_release_is_the_leaders_moving() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    squad.take_said();
    squad.command(&mut sim, HUMAN, Command::Hold);
    let said = squad.take_said();
    assert_eq!((said[0].line, said[0].speaker), (Line::Hold, HUMAN), "hold up or standing by, said by the player");
    squad.command(&mut sim, HUMAN, Command::Hold);
    let said = squad.take_said();
    assert_eq!(said[0].line, Line::Proceed);
    assert_eq!(said[0].speaker, squad.members[0].slot, "moving, said by the leader");
}

#[test]
fn the_answer_to_new_rules_comes_a_second_later_as_roger_ack_or_check() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    squad.take_said();
    squad.roe_ready = 0.0;
    squad.command(&mut sim, HUMAN, Command::TeamRoe);
    let t = sim.time;
    assert!(squad.take_said_at(t + 0.9).is_empty(), "not yet");
    let said = squad.take_said_at(t + 1.0);
    assert_eq!(said.len(), 1);
    assert!(matches!(said[0].line, Line::Kind(voice::K_ROGER | voice::K_ACK | voice::K_CHECK)));
    assert_eq!(said[0].speaker, squad.members[0].slot);
    // Each of the three comes at its share of a roll of 100
    let mut seen = std::collections::HashSet::new();
    for roll in [0.1f32, 0.4, 0.8] {
        sim.time = roll;
        squad.roe_ready = 0.0;
        squad.command(&mut sim, HUMAN, Command::TeamSpeed);
        seen.extend(squad.take_said().iter().map(|s| s.line));
    }
    assert_eq!(seen.len(), 3);
}

#[test]
fn a_teammate_the_player_hurts_says_watch_and_one_hurt_by_anyone_else_does_not() {
    use crate::combat::{BodyPart, Facing};
    use crate::sim::{Cause, Wound};
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    go(&mut sim, &mut squad, 0.5);
    squad.take_said();
    let (mate, other) = (squad.members[0].slot, squad.members[1].slot);
    let at = sim.players[mate].player.pos;
    let shot = || Wound::Shot(BodyPart::Torso, Facing::Front);
    // A terrorist's bullet, a teammate's, the player's own bullet on himself: no word
    sim.hurt_player(mate, None, 20.0, at, shot(), Cause::Terrorist, &mut Vec::new());
    squad.call_out(&sim, HUMAN);
    let by_mate = Some(sim.occupant(other));
    sim.hurt_player(mate, by_mate, 5.0, at, shot(), Cause::Shot, &mut Vec::new());
    squad.call_out(&sim, HUMAN);
    assert!(squad.take_said().iter().all(|s| !matches!(s.line, Line::Kind(k) if k == voice::K_WATCH)));
    // The player's bullet: the one hit says it
    let by_me = Some(sim.occupant(HUMAN));
    sim.hurt_player(mate, by_me, 5.0, at, shot(), Cause::Shot, &mut Vec::new());
    squad.call_out(&sim, HUMAN);
    let said: Vec<Said> = squad.take_said().into_iter().filter(|s| s.line == Line::Kind(voice::K_WATCH)).collect();
    assert_eq!(kinds(&said), [(Line::Kind(voice::K_WATCH), None)]);
    assert_eq!(said[0].speaker, mate, "the one who was hit");
    // His grenade counts too, and a hit on himself does not
    sim.player_hits.clear();
    sim.hits_taken.clear();
    sim.hurt_player(other, by_me, 5.0, at, Wound::Blast(Facing::Front), Cause::Grenade, &mut Vec::new());
    squad.call_out(&sim, HUMAN);
    assert!(squad.take_said().iter().any(|s| s.speaker == other && s.line == Line::Kind(voice::K_WATCH)));
    sim.player_hits.clear();
    sim.hits_taken.clear();
    sim.hurt_player(HUMAN, by_me, 5.0, at, shot(), Cause::Shot, &mut Vec::new());
    squad.call_out(&sim, HUMAN);
    assert!(squad.take_said().is_empty());
    // The next tick forgets the hits
    go(&mut sim, &mut squad, 0.1);
    assert!(sim.player_hits.is_empty());
}

/// Hit `slot` for `amount`, call out, and give what was said, with the hit lines (104 to 113) alone
fn hit_and_listen(sim: &mut Sim, squad: &mut Squad, slot: usize, amount: f32) -> Vec<Said> {
    use crate::combat::{BodyPart, Facing};
    use crate::sim::{Cause, Wound};
    sim.hits_taken.clear();
    let at = sim.players[slot].player.pos;
    sim.hurt_player(slot, None, amount, at, Wound::Shot(BodyPart::Torso, Facing::Front), Cause::Terrorist, &mut Vec::new());
    squad.call_out(sim, HUMAN);
    squad.take_said().into_iter().filter(|s| matches!(s.line, Line::Kind(k) if (voice::K_CLOSE..voice::K_CLOSE + 10).contains(&k))).collect()
}

fn hit_kinds(said: &[Said]) -> Vec<u8> {
    said.iter().map(|s| match s.line { Line::Kind(k) => k, _ => 0 }).collect()
}

#[test]
fn a_teammate_hit_says_a_wound_line_by_how_he_stands_after_the_hit() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    go(&mut sim, &mut squad, 0.5);
    squad.take_said();
    let mate = squad.members[0].slot;
    // By the rules before `stock_ai_leftovers`, as an older recording has them
    sim.stock_ai_leftovers = false;
    // Whole after the hit (no harm taken): clos1 or clos2 one time in five, else nothing
    let mut close = 0;
    for k in 0..300 {
        sim.players[mate].hp = crate::sim::PLAYER_HP;
        sim.time = 1.0 + k as f32 * 0.037;
        let said = hit_and_listen(&mut sim, &mut squad, mate, 1.0);
        assert!(said.len() <= 1);
        for s in &said {
            assert_eq!(s.speaker, mate);
            assert!([104, 105].contains(&hit_kinds(&said)[0]));
            close += 1;
        }
    }
    assert!((30..=90).contains(&close), "about one in five of 300: {close}");
    // By that rule there is no close call: the first hit is a wound
    sim.stock_ai_leftovers = true;
    for k in 0..30 {
        sim.players[mate].hp = crate::sim::PLAYER_HP;
        sim.time = 1.0 + k as f32 * 0.037;
        let said = hit_and_listen(&mut sim, &mut squad, mate, 1.0);
        assert!(said.len() == 1 && (106..=110).contains(&hit_kinds(&said)[0]), "{:?}", hit_kinds(&said));
    }
    // Wounded after it: always one of wnd1-5, each turning up
    let mut seen = [0; 5];
    for k in 0..300 {
        sim.players[mate].hp = 50.0;
        sim.time = 1.0 + k as f32 * 0.037;
        let said = hit_and_listen(&mut sim, &mut squad, mate, 1.0);
        assert_eq!(said.len(), 1, "one line for one hit");
        seen[(hit_kinds(&said)[0] - 106) as usize] += 1;
    }
    assert!(seen.iter().all(|&n| n > 20), "{seen:?}");
}

#[test]
fn the_incapacitated_pick_one_of_three_and_a_downed_teammate_says_one_but_one_already_dead_or_the_player_say_nothing() {
    use crate::voice::{team_hit_kind, HitState};
    let picks: Vec<u8> = (0..300).filter_map(|r| team_hit_kind(HitState::Incapacitated, r * 100)).collect();
    assert_eq!(picks.len(), 300);
    assert!((111..=113).all(|k| picks.contains(&k)) && picks.iter().all(|k| (111..=113).contains(k)));
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    go(&mut sim, &mut squad, 0.5);
    squad.take_said();
    let mate = squad.members[0].slot;
    // The hit that downs him says an incapacitated line (inc1-3), once; a hit on one already down says nothing
    sim.god = false;
    let said = hit_and_listen(&mut sim, &mut squad, mate, 500.0);
    assert_eq!(said.len(), 1);
    assert!((111..=113).contains(&hit_kinds(&said)[0]), "{:?}", hit_kinds(&said));
    assert_eq!(said[0].speaker, mate);
    assert!(hit_and_listen(&mut sim, &mut squad, mate, 5.0).is_empty());
    // The player is hit, wounded or not: no radio line
    for k in 0..100 {
        sim.time = 2.0 + k as f32 * 0.05;
        sim.players[HUMAN].hp = if k % 2 == 0 { crate::sim::PLAYER_HP } else { 50.0 };
        assert!(hit_and_listen(&mut sim, &mut squad, HUMAN, 1.0).is_empty());
    }
}

#[test]
fn a_hit_lasts_one_tick_so_it_makes_one_line_only() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    go(&mut sim, &mut squad, 0.5);
    squad.take_said();
    let mate = squad.members[0].slot;
    sim.players[mate].hp = 50.0;
    assert_eq!(hit_and_listen(&mut sim, &mut squad, mate, 1.0).len(), 1);
    // Called out again in the same tick, or later ticks without a hit: nothing more
    go(&mut sim, &mut squad, 0.3);
    assert!(squad.take_said().iter().all(|s| !matches!(s.line, Line::Kind(k) if (104..114).contains(&k))));
}

// An Escort team's status answer, by the hostages it holds: none, it is assaulting (alsng); an
// ordinary hostage, esc1; the mission's primary-objective hostage, esc2
#[test]
fn an_escort_team_answers_by_the_hostages_it_holds() {
    let line = TeamLine { number: 1, player: false, up: 2, total: 2, step: "MoveTo".into(), action: "ESCORTING".into(), caption: None, hold: None, mode: RoeMode::Escort, speed: RoeSpeed::Normal, left: 0, at: None };
    assert_eq!(state_kind(&line, None), Some(voice::K_ASSAULTING));
    assert_eq!(state_kind(&line, Some(false)), Some(voice::K_ESCORT_HOSTAGE));
    assert_eq!(state_kind(&line, Some(true)), Some(voice::K_ESCORT_PRIMARY));
    assert_eq!((voice::KINDS[voice::K_ESCORT_HOSTAGE as usize], voice::KINDS[voice::K_ESCORT_PRIMARY as usize]), ("esc1", "esc2"));
    // The other modes do not look at hostages
    let recon = TeamLine { mode: RoeMode::Recon, ..line };
    assert_eq!(state_kind(&recon, Some(true)), Some(voice::K_RECON));
}

// CL01: the Ambassador is the mission's primary objective. Red, on Escort, answers alsng with no
// hostage, esc2 holding the Ambassador, esc1 holding a hostage that is not a primary objective.
#[test]
fn cl01_an_escort_team_holding_the_ambassador_answers_esc2() {
    // The level as the mission sets it (its characters kept where the rules know them), the player
    // at its first spawn and red beside him
    let Some((mut sim, spawns)) = level("cl01") else {
        eprintln!("SKIPPED: no CL01 level data, so the escort answer on it is not checked");
        return;
    };
    let ambassador = sim.npcs.iter().position(|n| n.name == "Ambassador").expect("the Ambassador");
    assert!(sim.npcs[ambassador].primary, "Is Primary Objective 1");
    assert!(sim.npcs.iter().filter(|n| n.terrorist).all(|n| !n.primary));
    // The mission's rules, as a game started on it has them: who is a hostage
    let roles = sim.npcs.iter().map(|n| if n.terrorist { crate::sim::rules::Role::Terrorist } else { crate::sim::rules::Role::Hostage }).collect();
    sim.start_rules(crate::sim::rules::MissionRules::new(crate::mission::Kind::HostageRescue, crate::objectives::VicCond::parse(""), roles, None));
    let mut squad = Squad::new(None);
    squad.set_plan(0, &[], true);
    let p = sim.players[HUMAN].player.pos;
    let mut t = squad.sibling();
    assert_eq!(t.raise_team(&mut sim, &[[p[0] + 60.0, p[1], p[2]], [p[0] + 120.0, p[1], p[2]]], 0.0).len(), 2);
    t.set_plan(1, &[mv(p[0] + 2000.0, p[2])], false);
    t.team.mode = RoeMode::Escort;
    let leader = t.members[0].slot;
    squad.add_team(t);
    assert!(!spawns.is_empty());
    let t = &squad.others[0];
    let colour = Line::Kind(voice::colour_kind(t.team.number));
    let answer = |sim: &mut Sim, squad: &mut Squad| {
        squad.take_said();
        squad.command(sim, HUMAN, Command::TeamStatus);
        squad.take_said().into_iter().find(|s| s.line == colour).and_then(|s| s.then)
    };
    assert_eq!(answer(&mut sim, &mut squad), Some(Line::Kind(voice::K_ASSAULTING)), "no hostage");
    sim.tell_hostage(ambassador, crate::sim::rules::Care::Following(leader));
    assert_eq!(answer(&mut sim, &mut squad), Some(Line::Kind(voice::K_ESCORT_PRIMARY)), "the Ambassador");
    sim.npcs[ambassador].primary = false;
    assert_eq!(answer(&mut sim, &mut squad), Some(Line::Kind(voice::K_ESCORT_HOSTAGE)), "an ordinary hostage");
}

// Status answers: a team waiting for a go code says it is in position, one whose plan is done or
// that holds says it is waiting
#[test]
fn each_status_state_gives_its_answer_word() {
    let mut line = TeamLine { number: 3, player: false, up: 2, total: 2, step: "hold".into(), action: "HOLDING".into(), caption: None, hold: None, mode: RoeMode::Engage, speed: RoeSpeed::Normal, left: 0, at: None };
    for (step, kind) in [("WaitFor", voice::K_IN_POSITION), ("waiting", voice::K_WAITING), ("hold", voice::K_WAITING)] {
        line.step = step.into();
        assert_eq!(state_kind(&line, None), Some(kind), "{step}");
    }
}

#[test]
fn the_players_own_team_answers_the_status_call_while_he_watches() {
    let (mut sim, mut squad) = two_teams(1, 2, (-300.0, -200.0), &[mv(-300.0, 100.0), Step::WaitFor { code: 1 }]);
    go(&mut sim, &mut squad, 1.0);
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    go(&mut sim, &mut squad, 0.5);
    squad.take_said();
    squad.command(&mut sim, HUMAN, Command::TeamStatus);
    let said = squad.take_said();
    let colours: Vec<Line> = said.iter().skip(1).map(|s| s.line).collect();
    assert_eq!(said[0].line, Line::Status);
    assert_eq!(colours, [Line::Kind(voice::K_BLUE), Line::Kind(voice::K_RED)], "own team (blue) first, then red");
    assert_eq!(said[1].speaker, HUMAN, "the watched leader of the own team answers");
}

/// The team-hit lines (104 to 113) said by anyone, from all teams
fn hit_lines(said: Vec<Said>) -> Vec<Said> {
    said.into_iter().filter(|s| matches!(s.line, Line::Kind(k) if (voice::K_CLOSE..voice::K_CLOSE + 10).contains(&k))).collect()
}

#[test]
fn an_ai_operative_says_his_hit_line_by_how_he_stands_after_the_hit_and_every_team_hears_it() {
    use crate::combat::{BodyPart, Facing};
    use crate::sim::{Cause, Wound};
    let (mut sim, mut squad) = two_teams(1, 2, (-300.0, -200.0), &[]);
    go(&mut sim, &mut squad, 0.5);
    squad.take_said();
    sim.god = false;
    let other = squad.others[0].members[0].slot;
    let shot = || Wound::Shot(BodyPart::Torso, Facing::Front);
    // By the rules before `stock_ai_leftovers`, as an older recording has them: whole before, alive after, out of god mode,
    // a close call, clos1 or clos2 one time in five (rr's first-hit roll), never a wound line
    sim.stock_ai_leftovers = false;
    let mut close = 0;
    for k in 0..100 {
        sim.players[other].hp = crate::sim::PLAYER_HP;
        sim.time = 1.0 + k as f32 * 0.037;
        sim.hits_taken.clear();
        let at = sim.players[other].player.pos;
        sim.hurt_player(other, None, 1.0, at, shot(), Cause::Terrorist, &mut Vec::new());
        assert!(sim.players[other].hp < crate::sim::PLAYER_HP, "the hit took health");
        squad.call_out(&sim, HUMAN);
        let said = hit_lines(squad.take_said());
        assert!(said.len() <= 1);
        if let Some(s) = said.first() {
            assert_eq!(s.speaker, other);
            assert!((104..=105).contains(&hit_kinds(&said)[0]), "{:?}", hit_kinds(&said));
            close += 1;
        }
    }
    assert!(close > 0, "a first hit can still be a close call");
    sim.stock_ai_leftovers = true;
    // Not whole before, wounded after: always a wound line
    for k in 0..50 {
        sim.players[other].hp = 50.0;
        sim.time = 1.0 + k as f32 * 0.037;
        sim.hits_taken.clear();
        let at = sim.players[other].player.pos;
        sim.hurt_player(other, None, 1.0, at, shot(), Cause::Terrorist, &mut Vec::new());
        squad.call_out(&sim, HUMAN);
        let said = hit_lines(squad.take_said());
        assert_eq!(said.len(), 1, "another team's man is heard");
        assert_eq!(said[0].speaker, other);
        assert!((106..=110).contains(&hit_kinds(&said)[0]), "{:?}", hit_kinds(&said));
    }
    // The hit that puts him down: incapacitated, one of inc1-3
    sim.hits_taken.clear();
    let at = sim.players[other].player.pos;
    sim.hurt_player(other, None, 500.0, at, shot(), Cause::Terrorist, &mut Vec::new());
    squad.call_out(&sim, HUMAN);
    let said = hit_lines(squad.take_said());
    assert_eq!(said.len(), 1);
    assert!((111..=113).contains(&hit_kinds(&said)[0]), "{:?}", hit_kinds(&said));
}

#[test]
fn the_man_the_player_controls_gets_no_hit_line_but_a_watched_one_does() {
    use crate::combat::{BodyPart, Facing};
    use crate::sim::{Cause, Wound};
    let (mut sim, mut squad) = two_teams(1, 2, (-300.0, -200.0), &[]);
    go(&mut sim, &mut squad, 0.5);
    squad.take_said();
    let hit = |sim: &mut Sim, squad: &mut Squad, slot: usize| {
        sim.hits_taken.clear();
        sim.players[slot].hp = 50.0;
        let at = sim.players[slot].player.pos;
        sim.hurt_player(slot, None, 1.0, at, Wound::Shot(BodyPart::Torso, Facing::Front), Cause::Terrorist, &mut Vec::new());
        squad.call_out(sim, HUMAN);
        hit_lines(squad.take_said())
    };
    assert!(hit(&mut sim, &mut squad, HUMAN).is_empty(), "the controlled man");
    // A teammate the player takes over is his: no line; the body left to the AI speaks
    let to = squad.switch(&mut sim, HUMAN).expect("the next member");
    squad.tick(&mut sim, to, crate::sim::Input::default());
    squad.take_said();
    let hit_to = |sim: &mut Sim, squad: &mut Squad, slot: usize| {
        sim.hits_taken.clear();
        sim.players[slot].hp = 50.0;
        let at = sim.players[slot].player.pos;
        sim.hurt_player(slot, None, 1.0, at, Wound::Shot(BodyPart::Torso, Facing::Front), Cause::Terrorist, &mut Vec::new());
        squad.call_out(sim, to);
        hit_lines(squad.take_said())
    };
    assert!(hit_to(&mut sim, &mut squad, to).is_empty(), "the man taken over");
    assert_eq!(hit_to(&mut sim, &mut squad, HUMAN).len(), 1, "the body left to the AI");
    // Back to the first man, then watching: he is the AI's, and speaks as any AI man
    let back = squad.switch(&mut sim, to).expect("back");
    assert_eq!(back, HUMAN);
    squad.tick(&mut sim, HUMAN, crate::sim::Input::default());
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    go(&mut sim, &mut squad, 0.1);
    squad.take_said();
    let said = hit(&mut sim, &mut squad, HUMAN);
    assert_eq!(said.len(), 1, "watched");
    assert_eq!(said[0].speaker, HUMAN);
}

#[test]
fn an_operative_of_a_female_actor_gets_a_womans_voice() {
    let woman = crate::actor::parse("Hana", "\"Hana Test\"\t// Actor Name\n\"FEMALE\"\t// Sex, MALE or FEMALE\n");
    let man = crate::actor::parse("Joe", "\"Joe Test\"\t// Actor Name\n\"MALE\"\t// Sex, MALE or FEMALE\n");
    let (_, mut squad) = room(2);
    let (a, b) = (squad.members[0].slot, squad.members[1].slot);
    squad.set_actor(a, &woman, "Grey Light-MP5");
    squad.set_actor(b, &man, "Grey Light-MP5");
    squad.set_actor(HUMAN, &woman, "");
    assert_eq!((squad.sex_of(a), squad.sex_of(b), squad.sex_of(HUMAN)), (crate::actor::Sex::Female, crate::actor::Sex::Male, crate::actor::Sex::Female));
    assert_eq!(squad.card_of(a).map(|c| c.name.as_str()), Some("Hana Test"));
}

#[test]
fn an_operative_speaks_on_the_radio_at_his_actors_pitch() {
    let low = crate::actor::parse("Low", "\"Low Test\"\t// Actor Name\n900\t// Radio voice pitch adjustment (1000 = normal)\n");
    let high = crate::actor::parse("High", "\"High Test\"\t// Actor Name\n1060\t// Radio voice pitch adjustment (1000 = normal)\n");
    let (_, mut squad) = room(2);
    let (a, b) = (squad.members[0].slot, squad.members[1].slot);
    squad.set_actor(a, &low, "Grey Light-MP5");
    squad.set_actor(b, &high, "Grey Light-MP5");
    assert_eq!((squad.pitch_of(a), squad.pitch_of(b)), (Some(900.0), Some(1060.0)));
    assert_eq!(squad.pitch_of(HUMAN), None, "no actor given: none, the radio's normal");
}

// The original's rule: the operative whose bullet put a terrorist down says one of the three
// tango-down lines, a third of the time each; said by the operative the player controls, the
// radio drops it, and a terrorist that falls with no operative's bullet on him is not called
#[test]
fn a_terrorist_down_is_called_by_the_teammate_who_shot_him() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    for x in [300.0, 320.0, 340.0, 360.0] {
        sim.npcs.push(terrorist_at([x, 0.0, 100.0]));
    }
    go(&mut sim, &mut squad, 0.5);
    squad.take_said();
    let fell = |sim: &mut Sim, i: usize| sim.npcs[i].health.state = crate::combat::NpcState::Dead { motion: "thdu_e2", start: sim.time };
    // No one's bullet (a blast, a fall): no call
    fell(&mut sim, 0);
    squad.call_out(&sim, HUMAN);
    assert!(squad.take_said().is_empty());
    // The player's own: no call
    fell(&mut sim, 1);
    sim.bullet_kills = vec![(HUMAN, 1)];
    squad.call_out(&sim, HUMAN);
    assert!(squad.take_said().is_empty());
    // A teammate's, the second in file: he says it, once
    let shooter = squad.members[1].slot;
    fell(&mut sim, 2);
    sim.bullet_kills = vec![(shooter, 2)];
    squad.call_out(&sim, HUMAN);
    let said = squad.take_said();
    assert_eq!(said.len(), 1);
    assert!(matches!(said[0].line, Line::Kind(k) if (voice::K_TANGO_DOWN..voice::K_TANGO_DOWN + 3).contains(&k)), "{:?}", said[0].line);
    assert_eq!(said[0].speaker, shooter);
    // The next tick forgets the kills: no second call
    go(&mut sim, &mut squad, 0.1);
    assert!(sim.bullet_kills.is_empty());
    assert!(squad.take_said().is_empty(), "said once");
    // The roll of 100 splits the three lines at 33 and 67
    fell(&mut sim, 3);
    for (time, k) in [(10.32, 0), (10.335, 1), (10.665, 1), (10.675, 2), (10.995, 2)] {
        sim.time = time;
        sim.bullet_kills = vec![(shooter, 3)];
        squad.call_out(&sim, HUMAN);
        assert_eq!(squad.take_said()[0].line, Line::Kind(voice::K_TANGO_DOWN + k), "{time}");
    }
}

/// cl01 with its plan, the other teams' plans emptied, and the player's team beside the player at
/// the room order card's spot (test-runs/teams.toml, flashbang-room-order): before the 106 doors
fn cl01_at_the_106_door() -> Option<(Sim, Squad)> {
    let (mut sim, mut squad, _) = cl01_plan()?;
    for t in &mut squad.others {
        t.team.queue.clear();
    }
    let p = [23950.0, 32668.0, 33004.0];
    let floor = sim.world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]);
    sim.players[HUMAN].player = Player::new([p[0], floor, p[2]]);
    sim.players[HUMAN].look.0 = crate::sim::quantize(270.0);
    // Three of the player's team, as a full team of four with the player (the plan's own has one)
    let have = squad.members.len();
    if have < 3 {
        let near: Vec<V3> = (0..3 - have).map(|k| [p[0] + 90.0 + 80.0 * k as f32, floor, p[2] - 90.0]).collect();
        squad.enlist_at(&mut sim, HUMAN, &near, 3 - have);
    }
    squad.place_team(&mut sim, HUMAN);
    // The player's team, following
    squad.set_plan(squad.team.number, &[], true);
    // These scenes check the room entry after the order too: an addition, off unless turned on
    squad.room_entry = true;
    Some((sim, squad))
}

/// The aim from the player's eye at `to`
fn aim_at(sim: &Sim, to: V3) -> (f32, f32) {
    let d = sub(to, sim.eye(HUMAN));
    (yaw_of(d), crate::net::bot::pitch_of(d))
}

/// What a room order did on cl01, tick by tick
#[derive(Default)]
struct Watched {
    opened_at: Option<f32>,
    at_open: Vec<V3>,
    /// How many members were crouched when the door opened
    crouched_at_open: usize,
    /// How many members were past the doorway at the end
    inside_end: usize,
    bang: Option<(f32, V3)>,
    logs: Vec<String>,
    /// The most members past the doorway at once after the bang
    inside_after: usize,
    /// Where each member was on each tick before the door opened
    before: Vec<Vec<V3>>,
    /// Where each member was when the charge went off (a breach)
    at_blast: Vec<V3>,
}

/// `door_bang`: the door giving way (a breach) is the moment the team goes in after, as a bang is
fn watch(sim: &mut Sim, squad: &mut Squad, doors: &[usize], d: &Doorway, seconds: f32, door_bang: bool) -> Watched {
    let slots: Vec<usize> = squad.members.iter().map(|m| m.slot).collect();
    let mut w = Watched::default();
    for _ in 0..(seconds / TICK) as usize {
        let had = !sim.gadgets.placed.is_empty();
        let input = stand(sim);
        let events = squad.tick(sim, HUMAN, input);
        if w.opened_at.is_none() {
            w.before.push(slots.iter().map(|&s| sim.players[s].player.pos).collect());
        }
        if w.opened_at.is_none() && doors.iter().any(|&i| sim.door_states[i].opening) {
            w.opened_at = Some(sim.time);
            w.at_open = slots.iter().map(|&s| sim.players[s].player.pos).collect();
            w.crouched_at_open = slots.iter().filter(|&&s| sim.players[s].player.crouched).count();
        }
        if w.bang.is_none() {
            w.bang = events.iter().find_map(|e| match e { Event::Flash { point, .. } => Some((sim.time, *point)), _ => None });
        }
        if had && sim.gadgets.placed.is_empty() && w.at_blast.is_empty() {
            w.at_blast = slots.iter().map(|&s| sim.players[s].player.pos).collect();
            w.bang.get_or_insert((sim.time, d.centre));
        }
        // A door shot or blown open is the moment the team goes in after
        if door_bang && w.bang.is_none() && w.opened_at.is_some() && doors.iter().any(|&i| sim.door_states[i].open >= 1.0) {
            w.bang = Some((sim.time, d.centre));
            if w.at_open.is_empty() {
                w.at_open = slots.iter().map(|&s| sim.players[s].player.pos).collect();
            }
        }
        if w.bang.is_some() {
            w.inside_after = w.inside_after.max(slots.iter().filter(|&&s| d.depth(sim.players[s].player.pos) > 50.0).count());
        }
        w.logs.extend(logs(&events));
    }
    w.inside_end = slots.iter().filter(|&&s| d.depth(sim.players[s].player.pos) > 50.0).count();
    w
}

#[test]
fn on_cl01_a_flashbang_order_at_the_106_door_stacks_both_sides_opens_throws_deep_and_the_team_goes_in() {
    a_flashbang_order_at_the_106_door(None);
}

/// The thrower's aim reads its eye, so the throw holds from a lower eye too
#[test]
fn on_cl01_a_flashbang_order_at_the_106_door_goes_in_as_deep_from_lower_eyes() {
    a_flashbang_order_at_the_106_door(Some((150.0, 75.0)));
}

/// The flashbang order at CL01's 106 door, with other eye heights (standing, crouched) when given
fn a_flashbang_order_at_the_106_door(eyes: Option<(f32, f32)>) {
    let Some((mut sim, mut squad)) = cl01_at_the_106_door() else { return };
    if let Some((standing, crouched)) = eyes {
        sim.world.set_test_eyes(standing, crouched);
    }
    // This scene tests opening an unlocked door from the stack; cl01's 106_door01 starts map-locked
    sim.gadgets.locked.clear();
    let slots: Vec<usize> = squad.members.iter().map(|m| m.slot).collect();
    assert!(slots.len() >= 2, "the player's team has two members or more: {slots:?}");
    for &s in &slots {
        carry(&mut sim, s, GrenadeDef::flashbang(), 3);
    }
    let look = [24467.0, 32830.0, 33000.0];
    let aim = aim_at(&sim, look);
    assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::TeamFlash, Some(aim), None), "Team: Flashbang Room");
    let Some(Step::GrenadeRoom { at, .. }) = squad.team.queue.front().map(|q| q.step.clone()) else { panic!("no step queued") };
    let lead = sim.players[slots[0]].player.pos;
    let (d, doors) = doorway_near(&sim, at, lead).expect("a doorway near the point");
    let names: Vec<String> = doors.iter().map(|&i| sim.doors[i].name.clone()).collect();
    println!("106: point {at:?}, doorway {d:?}, doors {names:?}");
    assert!(names.iter().any(|n| n.starts_with("106")), "the doorway is the 106 door's: {names:?}");
    // How deep the room is, from just past the leaf (the door is shut now)
    let room_depth = 30.0 + sim.world.raycast([d.centre[0] - d.normal[0] * 30.0, d.centre[1] + 100.0, d.centre[2] - d.normal[2] * 30.0], [-d.normal[0], 0.0, -d.normal[2]], 3000.0).unwrap_or(3000.0);
    let w = watch(&mut sim, &mut squad, &doors, &d, 40.0, false);
    let info = detail_of(&squad, "info");
    for l in &info {
        println!("info: {l}");
    }
    for l in w.logs.iter().filter(|l| l.contains("flash") || l.contains("threw")) {
        println!("log: {l}");
    }
    // The stack: every member beside the doorway on the team's side when the door opens, the
    // opener and the thrower on both sides of it
    let opened = w.opened_at.unwrap_or_else(|| panic!("the door was not opened: {info:?} {:?}", detail_of(&squad, "skipped")));
    println!("stack when the door opened at {opened:.1}: {:?}", w.at_open.iter().map(|p| (d.across(*p).round(), (-d.depth(*p)).round())).collect::<Vec<_>>());
    let opener = info.iter().find_map(|l| l.split("opener slot ").nth(1)?.split(',').next()?.parse::<usize>().ok()).expect("an opener");
    // (the opener has left his spot for the door)
    for (_, p) in w.at_open.iter().enumerate().filter(|&(k, _)| slots[k] != opener) {
        assert!(d.depth(*p) < 0.0 && d.across(*p).abs() > d.width * 0.5, "a member stands beside the doorway on the team's side: across {:.0}, out {:.0}", d.across(*p), -d.depth(*p));
    }
    assert_eq!(w.crouched_at_open, 0, "the stack stands, as the original's does");
    let thrower = info.iter().find_map(|l| l.split("thrower slot ").nth(1)?.split(',').next()?.parse::<usize>().ok()).expect("a thrower");
    // They stood stacked, the opener and the thrower on both sides of the doorway, before the opener went to the door
    let across = |at: &[V3], slot: usize| d.across(at[slots.iter().position(|&s| s == slot).unwrap()]);
    let stacked = |at: &Vec<V3>| at.iter().all(|p| d.depth(*p) < 0.0 && d.across(*p).abs() > d.width * 0.5) && (thrower == opener || across(at, thrower) * across(at, opener) < 0.0);
    assert!(w.before.iter().any(stacked), "the opener and the thrower are on both sides of the doorway");
    assert!(info.iter().any(|l| l.contains(&format!("opened by slot {opener}"))), "the opener opened the door: {info:?}");
    // The throw: hard, level through the doorway, and the bang well inside the room
    let (bang_at, point) = w.bang.expect("a flashbang went off");
    assert!(bang_at > opened);
    let depth = d.depth(point);
    println!("bang {depth:.0} into a room {room_depth:.0} deep, {:.0} along the doorway", d.across(point));
    assert!(depth >= 300.0_f32.min(room_depth * 0.5), "the flashbang went off {depth:.0} inside a room {room_depth:.0} deep");
    let power = w.logs.iter().find_map(|l| l.split("threw a grenade at ").nth(1)?.split('%').next()?.parse::<f32>().ok()).expect("a throw");
    assert!(power >= 90.0, "thrown at {power}%");
    // No member flashed beyond what the original allows: none sees it, none in its blast's line
    for l in w.logs.iter().filter(|l| l.contains("flashbang flashed player")) {
        assert!(!l.contains("Strong"), "{l}");
    }
    // The stack's places at the door's opening stand for where the members were at the bang
    for p in &w.at_open {
        let eye = [p[0], p[1] + 160.0, p[2]];
        assert!(dist3(eye, point) > 1300.0 || !grenade::clear_between(&sim.world, point, eye), "a member at {p:?} had a clear line to the bang at {point:?}");
    }
    // Then the team goes in
    assert!(w.inside_after >= 2.min(slots.len()), "after the bang the team went into the room: {} inside", w.inside_after);
    assert!(told(&squad).contains(&("ClearRoom".to_string(), "done")), "{:?}", told(&squad));
    // and holds it while the player stays outside
    assert!(w.inside_end >= 1, "the room is held till the player comes: {} inside at the end", w.inside_end);
}

#[test]
fn on_cl01_a_breach_order_at_the_106_door_sets_the_charge_goes_back_blows_it_and_the_team_goes_in() {
    cl01_breach_order(false);
}

// The team's man sets and fires by the same rules the player's does
#[test]
fn on_cl01_a_breach_order_works_with_charges_set_and_fired_as_the_originals() {
    cl01_breach_order(true);
}

fn cl01_breach_order(charge_rules: bool) {
    let Some((mut sim, mut squad)) = cl01_at_the_106_door() else { return };
    sim.charge_rules = charge_rules;
    let slots: Vec<usize> = squad.members.iter().map(|m| m.slot).collect();
    for &s in &slots {
        sim.give_items(s, &[(breaching_charge(), 1)]);
    }
    let look = [24467.0, 32830.0, 33000.0];
    let aim = aim_at(&sim, look);
    let said = squad.command_aimed(&mut sim, HUMAN, Command::TeamBreach, Some(aim), None);
    assert_eq!(said, "Team: Breach Door");
    let Some(Step::BreachDoor { at, .. }) = squad.team.queue.front().map(|q| q.step.clone()) else { panic!("no step queued") };
    let (d, doors) = doorway_near(&sim, at, sim.players[slots[0]].player.pos).expect("a doorway near the point");
    let names: Vec<String> = doors.iter().map(|&i| sim.doors[i].name.clone()).collect();
    println!("breach: point {at:?}, doors {names:?}");
    let w = watch(&mut sim, &mut squad, &doors, &d, 40.0, true);
    let info = detail_of(&squad, "info");
    for l in &info {
        println!("info: {l}");
    }
    let carrier = slots[0];
    assert!(info.iter().any(|l| l.contains(&format!("slot {carrier} set the charge on door"))), "{info:?} {:?}", detail_of(&squad, "skipped"));
    assert!(!w.at_blast.is_empty(), "the charge went off");
    let door = doors.iter().copied().find(|i| sim.gadgets.blown.contains(i)).expect("the door was blown");
    let c = sim.doors[door].center(0.0);
    let from = flat(w.at_blast[0], c);
    println!("the carrier set it off from {from:.0}; the team at the blast: {:?}", w.at_blast.iter().map(|p| (d.across(*p).round(), (-d.depth(*p)).round())).collect::<Vec<_>>());
    assert!(from >= 150.0, "the carrier went back from the charge: {from:.0}");
    for p in &w.at_blast {
        assert!(d.depth(*p) < 0.0, "no member was in the room at the blast: {p:?}");
    }
    assert!(w.inside_after >= 2.min(slots.len()), "after the blast the team went into the room: {} inside", w.inside_after);
    assert!(told(&squad).contains(&("BreachDoor".to_string(), "done")));
}

#[test]
fn on_cl01_a_breach_order_with_no_charge_has_a_shotgun_shoot_the_106_lock_and_the_team_goes_in() {
    let Some(shotgun) = kit_gun("pw_shotgun.wpn") else { return };
    let Some((mut sim, mut squad)) = cl01_at_the_106_door() else { return };
    let slots: Vec<usize> = squad.members.iter().map(|m| m.slot).collect();
    sim.arm(slots[1], &[(shotgun, 3)]);
    let aim = aim_at(&sim, [24467.0, 32830.0, 33000.0]);
    assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::TeamBreach, Some(aim), None), "Team: Breach Door");
    let Some(Step::BreachDoor { at, .. }) = squad.team.queue.front().map(|q| q.step.clone()) else { panic!("no step queued") };
    let (d, doors) = doorway_near(&sim, at, sim.players[slots[0]].player.pos).expect("a doorway near the point");
    let w = watch(&mut sim, &mut squad, &doors, &d, 30.0, true);
    let info = detail_of(&squad, "info");
    for l in &info {
        println!("info: {l}");
    }
    assert!(info.iter().any(|l| l.contains(&format!("slot {} shot the lock of door 106", slots[1]))), "{info:?} {:?}", detail_of(&squad, "skipped"));
    assert!(w.opened_at.is_some());
    let p = w.at_open[1];
    println!("the shooter at the shot: {:.0} along, {:.0} out", d.across(p), -d.depth(p));
    assert!(d.depth(p) < 0.0, "it shot from the team's side");
    assert!(w.inside_after >= 2, "then the team went in: {}", w.inside_after);
    assert!(told(&squad).contains(&("BreachDoor".to_string(), "done")));
}

#[test]
fn the_strips_words_follow_the_step_under_way() {
    let at = [0.0; 3];
    let key = |step: Option<Step>, empty: bool, mode| caption_for(step.as_ref(), empty, mode);
    let e = RoeMode::Engage;
    assert_eq!(key(Some(Step::WaitFor { code: 2 }), false, e), Some(("TEAM_ACTION_WAITFORC", None)));
    assert_eq!(key(Some(Step::WaitFor { code: -1 }), false, e), None, "no go code named: no words");
    assert_eq!(key(Some(Step::Snipe { at, target: at, code: 1 }), false, e), Some(("TEAM_ACTION_SNIPING", Some(1))));
    assert_eq!(key(Some(Step::Cover { at, watch: at, code: -1 }), false, e), Some(("TEAM_ACTION_COVERING", None)));
    assert_eq!(key(Some(Step::Defend { at, code: 3 }), false, e), Some(("TEAM_ACTION_DEFENDING", Some(3))));
    assert_eq!(key(Some(Step::GrenadeRoom { grenade: Grenade::Flashbang, n: 0, at }), false, e), Some(("TEAM_ACTION_FLASHBANG", Some(0))));
    assert_eq!(key(Some(Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at }), false, e), Some(("TEAM_ACTION_GRENADE", None)));
    assert_eq!(key(Some(Step::BreachDoor { at, n: 2 }), false, e), Some(("TEAM_ACTION_BREACHINGDOOR", None)), "no letter: which breach it is is not known");
    assert_eq!(key(Some(Step::ManipulateObject { name: "bomb".into() }), false, e), Some(("TEAM_ACTION_SPECIAL", None)));
}

#[test]
fn only_a_move_and_the_rules_say_the_rule_of_engagement_and_an_empty_plan_waits() {
    let at = [0.0; 3];
    let key = |step: Option<Step>, empty: bool, mode| caption_for(step.as_ref(), empty, mode);
    for step in [Step::MoveTo { at, flag: 0 }, Step::Mode(RoeMode::Recon), Step::Speed(RoeSpeed::Blitz)] {
        assert_eq!(key(Some(step.clone()), false, RoeMode::Recon), Some(("TEAM_ACTION_RECON", None)), "{step:?}");
    }
    assert_eq!(key(Some(Step::MoveTo { at, flag: 0 }), false, RoeMode::SilentEngage), Some(("TEAM_ACTION_INFILTRATING", None)));
    assert_eq!(key(Some(Step::MoveTo { at, flag: 0 }), false, RoeMode::Engage), Some(("TEAM_ACTION_ASSAULTING", None)));
    assert_eq!(key(Some(Step::MoveTo { at, flag: 0 }), false, RoeMode::Escort), None, "an escort's words are not known");
    // Steps that may be actions of their own say nothing
    assert_eq!(key(Some(Step::ClearRoom { at }), false, RoeMode::Engage), None);
    assert_eq!(key(Some(Step::Other("x".into())), false, RoeMode::Engage), None);
    // Nothing under way: waiting when nothing is queued, else nothing
    assert_eq!(key(None, true, RoeMode::Engage), Some(("TEAM_ACTION_PLANCOMPLETE", None)));
    assert_eq!(key(None, false, RoeMode::Engage), None);
}

#[test]
fn a_team_that_follows_the_player_says_the_words_of_the_waypoint_it_is_at() {
    // The player's team runs no step while it follows, but its current waypoint is the next one in
    // the plan: the blue row says ASSAULTING, or the wait of a plan that stops there
    let (sim, mut squad) = room(2);
    squad.set_plan(0, &[mv(100.0, 0.0), mv(200.0, 0.0)], true);
    let line = squad.line(&sim, Some(HUMAN));
    assert_eq!(line.step, "follow");
    assert_eq!(line.caption, Some(("TEAM_ACTION_ASSAULTING", None)));
    squad.set_plan(0, &[Step::WaitFor { code: 1 }], true);
    assert_eq!(squad.line(&sim, Some(HUMAN)).caption, Some(("TEAM_ACTION_WAITFORB", None)));
    // A plan with nothing left waits, as before
    squad.set_plan(0, &[], true);
    assert_eq!(squad.line(&sim, Some(HUMAN)).caption, Some(("TEAM_ACTION_PLANCOMPLETE", None)));
}

#[test]
fn ordered_snipe_and_cover_posts_are_taken_and_a_go_code_releases_them() {
    for order in [Command::TeamSnipe, Command::TeamCover] {
        let (mut sim, mut squad) = room(2);
        squad.set_plan(0, &[], true);
        assert!(squad.command_aimed(&mut sim, HUMAN, order, Some(floor_ahead()), None).starts_with("Team: "));
        go(&mut sim, &mut squad, 6.0);
        let held = squad.team.current().cloned();
        assert!(matches!(held, Some(Step::Snipe { .. } | Step::Cover { .. })), "{order:?}: {held:?} {:?}", told(&squad));
        squad.command(&mut sim, HUMAN, Command::GoCode(1));
        go(&mut sim, &mut squad, 1.0);
        assert!(squad.team.current().is_none(), "{order:?}");
        assert_eq!(squad.order(), Order::Follow);
    }
}

#[test]
fn after_a_team_change_the_orders_and_go_codes_go_to_the_team_now_controlled() {
    let (mut sim, mut squad) = two_teams(1, 2, (200.0, 0.0), &[Step::WaitFor { code: 0 }]);
    let a = squad.switch_team(&mut sim, HUMAN, 1).expect("switched");
    squad.set_follow(false);
    squad.command_aimed(&mut sim, a, Command::TeamDefend, Some(floor_ahead()), None);
    assert!(squad.team.queue.front().is_some_and(|q| q.order && matches!(q.step, Step::Defend { .. })), "the controlled team got the order");
    assert!(squad.others[0].team.queue.iter().all(|q| !q.order), "the team left behind got none");
    // A go code is the game's, not the team's: any team's wait sees it
    assert_eq!(squad.command(&mut sim, a, Command::GoCode(0)), "Go code: ALPHA");
    assert_eq!(squad.go_codes()[0], sim.time);
}

#[test]
fn a_team_walking_on_an_order_outside_its_plan_says_its_rules_move_words_and_an_idle_one_waits() {
    let (sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    let at = [100.0, 0.0, 0.0];
    for (mode, key) in [(RoeMode::Engage, "TEAM_ACTION_ASSAULTING"), (RoeMode::SilentEngage, "TEAM_ACTION_INFILTRATING"), (RoeMode::Recon, "TEAM_ACTION_RECON")] {
        squad.team.mode = mode;
        squad.order = Order::Go { point: at, reached: false };
        let line = squad.line(&sim, Some(HUMAN));
        assert_eq!(line.caption, Some((key, None)), "{mode:?}");
        assert_ne!(line.action, "WAITING");
        // There, and with nothing to do: waiting
        squad.order = Order::Go { point: at, reached: true };
        let line = squad.line(&sim, Some(HUMAN));
        assert_eq!(line.caption, Some(("TEAM_ACTION_PLANCOMPLETE", None)));
    }
    // Following the player is as it was
    squad.team.mode = RoeMode::Engage;
    squad.order = Order::Follow;
    let line = squad.line(&sim, Some(HUMAN));
    assert_eq!((line.step.as_str(), line.action.as_str()), ("follow", "ASSAULTING"));
    assert_eq!(line.caption, Some(("TEAM_ACTION_PLANCOMPLETE", None)));
}

#[test]
fn an_idle_team_with_an_empty_plan_says_waiting() {
    let (sim, squad) = two_teams(0, 1, (400.0, 0.0), &[]);
    let line = squad.team_lines(&sim, HUMAN).into_iter().find(|l| !l.player).expect("the other team");
    assert_eq!(line.action, "WAITING");
    assert_eq!(line.caption, Some(("TEAM_ACTION_PLANCOMPLETE", None)));
}

// ---- the smart tap on a door: stack up, then open and clear

/// The player's team of three in the box room, a wide door 100 ahead of them, and the order the
/// smart tap gives at it, under `ai`: the tap's message and the tick-by-tick account
fn tap_on_the_wide_door(ai: crate::sim::squad::RainbowAi) -> (Sim, Squad, &'static str, Vec<(f32, bool, Vec<V3>)>) {
    use crate::gesture::TapKind;
    use crate::sim::squad::Command;
    let (mut sim, mut squad) = room(3);
    squad.set_ai(ai, 5);
    add_wide_door(&mut sim, 100.0);
    let aim = aim_at(&sim, sim.doors[0].center(0.0));
    let said = squad.command_aimed(&mut sim, HUMAN, Command::Smart, Some(aim), Some(TapKind::Single));
    let slots: Vec<usize> = squad.members.iter().map(|m| m.slot).collect();
    let mut seen = Vec::new();
    for _ in 0..(30.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        seen.push((sim.time, sim.door_states[0].opening, slots.iter().map(|&s| sim.players[s].player.pos).collect()));
    }
    (sim, squad, said, seen)
}

#[test]
fn an_open_and_clear_opens_the_door_only_from_a_full_stack_and_otherwise_walks_to_it() {
    // A stack with no spot laid never counts as all there: the leader walks to the door
    assert_eq!(stack_next(false, true, 0.0), StackNext::Walk);
    // Everyone at a spot: open
    assert_eq!(stack_next(true, true, 1.0), StackNext::Open);
    // Not yet there: wait, then walk once the stack has waited its time
    assert_eq!(stack_next(true, false, STACK_LIMIT - 0.1), StackNext::Wait);
    assert_eq!(stack_next(true, false, STACK_LIMIT + 0.1), StackNext::Walk);
}

#[test]
fn a_smart_tap_on_a_door_shows_the_order_it_gives() {
    use crate::gesture::TapKind;
    use crate::sim::squad::Command;
    let (mut sim, mut squad) = room(3);
    add_wide_door(&mut sim, 100.0);
    let aim = aim_at(&sim, sim.doors[0].center(0.0));
    let said = squad.command_aimed(&mut sim, HUMAN, Command::Smart, Some(aim), Some(TapKind::Single));
    assert_eq!(said, "Team: Open and Clear");
    assert_eq!(squad.order_caption(sim.time), Some("OPEN AND CLEAR"));
}

fn smart_tap_on_a_door_stacks_then_opens_then_clears(ai: crate::sim::squad::RainbowAi) {
    let (_sim, squad, said, seen) = tap_on_the_wide_door(ai);
    assert_eq!(said, "Team: Open and Clear");
    // The telemetry still calls the pick a door, and the order is logged as an order
    assert!(squad.events.iter().any(|e| matches!(e, AiEvent::LbTap { picked: "door", .. })));
    assert!(told(&squad).contains(&("ManipulateObject".to_string(), "ordered")), "{:?}", told(&squad));
    // Not the stack order
    assert!(!matches!(squad.order(), Order::Stack { .. }), "{:?}", squad.order());
    // The stack comes first: every member beside the doorway on the team's side when the door opens
    let (t_open, _, at_open) = seen.iter().find(|(_, opening, _)| *opening).expect("the door was opened");
    for (k, p) in at_open.iter().enumerate() {
        assert!(p[0].abs() > 45.0 + 10.0 && p[2] < 100.0 - 30.0, "member {k} is not at its stack spot when the door opens: {p:?}");
    }
    // The open step finished, then the clear began and ended after it
    let log = told(&squad);
    let pos = |name: &str, what: &str| log.iter().position(|(s, w)| s == name && *w == what);
    let opened = pos("ManipulateObject", "done").unwrap_or_else(|| panic!("the open step did not finish: {log:?} {:?}", detail_of(&squad, "info")));
    let clear = log.iter().position(|(s, _)| s == "ClearRoom").unwrap_or_else(|| panic!("no clear: {log:?}"));
    assert!(opened < clear, "the clear came before the open finished: {log:?}");
    assert!(*t_open > 0.0);
}

#[test]
fn a_smart_tap_on_a_door_under_the_original_ai_stacks_then_opens_then_clears_the_room() {
    smart_tap_on_a_door_stacks_then_opens_then_clears(crate::sim::squad::RainbowAi::Original);
}

#[test]
fn a_smart_tap_on_a_door_under_elite_stacks_then_opens_then_clears_the_room() {
    smart_tap_on_a_door_stacks_then_opens_then_clears(crate::sim::squad::RainbowAi::Elite);
}

#[test]
fn a_smart_tap_on_a_door_with_no_doorway_still_stacks_the_team_up() {
    use crate::gesture::TapKind;
    use crate::sim::squad::Command;
    let (mut sim, mut squad) = room(3);
    let feet = sim.players[HUMAN].player.pos;
    add_door(&mut sim, [feet[0], 0.0, 250.0]);
    super::super::tests::make_doorless(&mut sim, 0);
    let aim = aim_at(&sim, sim.doors[0].center(0.0));
    assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::Smart, Some(aim), Some(TapKind::Single)), "Team: Stack Up");
    assert!(matches!(squad.order(), Order::Stack { .. }), "{:?}", squad.order());
}

// ---- the speed key's order and the go codes' window, as the original has them

#[test]
fn the_speed_key_goes_normal_blitz_cautious_normal() {
    assert_eq!(next_speed(RoeSpeed::Normal, true), RoeSpeed::Blitz);
    assert_eq!(next_speed(RoeSpeed::Blitz, true), RoeSpeed::Cautious);
    assert_eq!(next_speed(RoeSpeed::Cautious, true), RoeSpeed::Normal);
    let (_, mut squad) = room(1);
    assert_eq!(squad.cycle_speed(0.0, true), "Speed: BLITZ");
    assert_eq!(squad.cycle_speed(1.0, true), "Speed: CAUTIOUS");
    assert_eq!(squad.cycle_speed(2.0, true), "Speed: NORMAL");
}

#[test]
fn with_the_rule_off_it_goes_as_before() {
    assert_eq!(next_speed(RoeSpeed::Normal, false), RoeSpeed::Cautious);
    assert_eq!(next_speed(RoeSpeed::Cautious, false), RoeSpeed::Blitz);
    assert_eq!(next_speed(RoeSpeed::Blitz, false), RoeSpeed::Normal);
    // Through the command, the game's rule picks the order
    let (mut sim, mut squad) = room(1);
    sim.plan_execution = true;
    squad.command(&mut sim, HUMAN, Command::TeamSpeed);
    assert_eq!(squad.speed(), RoeSpeed::Blitz);
}

#[test]
fn the_mode_key_goes_assault_infiltrate_recon_escort_and_round() {
    let modes = [RoeMode::Engage, RoeMode::SilentEngage, RoeMode::Recon, RoeMode::Escort, RoeMode::Engage];
    for pair in modes.windows(2) {
        assert_eq!(next_mode(pair[0]), pair[1]);
    }
}

#[test]
fn a_code_in_the_window_releases_a_wait_and_an_older_one_is_missed_unless_given_since_set_out() {
    let never = [f32::NEG_INFINITY; 4];
    let given_at = |t: f32| [t, f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    // No code named: always
    assert!(code_in(&never, -1, 0.0, 0.0, false) && code_in(&never, -1, 0.0, 0.0, true));
    // Never given: no
    assert!(!code_in(&never, 0, 100.0, 0.0, true));
    // Given up to five seconds before the team comes
    assert!(code_in(&given_at(10.0), 0, 10.0, 0.0, false));
    assert!(code_in(&given_at(10.0), 0, 14.9, 0.0, false));
    // More than five seconds old, with early codes not counted: missed
    assert!(!code_in(&given_at(10.0), 0, 15.0, 0.0, false));
    assert!(!code_in(&given_at(10.0), 0, 40.0, 0.0, false));
    // The same code counts when it was given since the team set out for the wait
    assert!(code_in(&given_at(10.0), 0, 40.0, 9.0, true));
    assert!(code_in(&given_at(10.0), 0, 40.0, 9.9, true));
    // and not when the team set out after it, or at that very instant
    assert!(!code_in(&given_at(10.0), 0, 40.0, 10.0, true));
    assert!(!code_in(&given_at(10.0), 0, 40.0, 10.5, true));
    // Another code never does
    assert!(!code_in(&given_at(10.0), 1, 10.0, 0.0, true));
}

#[test]
fn grenade_and_breach_codes_use_the_same_test() {
    let codes = [10.0, f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
    // The room steps ask `released`: a code in its window; for an elite team also one given since it set out
    assert!(Squad::released(&codes, 0, 12.0, 11.0, 5.0, true, false));
    assert!(!Squad::released(&codes, 0, 40.0, 39.0, 5.0, true, false));
    assert!(Squad::released(&codes, 0, 40.0, 39.0, 5.0, true, true));
    assert!(!Squad::released(&codes, 0, 40.0, 39.0, 20.0, true, true));
    assert!(Squad::released(&codes, -1, 40.0, 39.0, 20.0, true, false));
    // Off: only a code given after the step began to wait
    assert!(!Squad::released(&codes, 0, 12.0, 11.0, 5.0, false, false));
    assert!(Squad::released(&codes, 0, 12.0, 9.0, 5.0, false, false));
}

/// A team that walks the long way round to a wait on Alpha: more than five seconds at the cautious pace
fn far_wait(original: bool, steps: &[Step]) -> (Sim, Squad) {
    let (mut sim, squad) = two_teams(0, 1, (-300.0, -200.0), steps);
    sim.plan_execution = original;
    (sim, squad)
}

// Infiltrating at Cautious the leader crouches along, the slowest walk
const LONG_WAY: [Step; 7] = [
    Step::Mode(RoeMode::SilentEngage),
    Step::Speed(RoeSpeed::Cautious),
    Step::MoveTo { at: [-300.0, 0.0, 100.0], flag: 0 },
    Step::MoveTo { at: [300.0, 0.0, 100.0], flag: 0 },
    Step::MoveTo { at: [300.0, 0.0, -200.0], flag: 0 },
    Step::MoveTo { at: [-300.0, 0.0, -200.0], flag: 0 },
    Step::WaitFor { code: 0 },
];

/// Tick until the team's wait is over or it has been seconds, with the time it was over (or none)
fn until_wait_done(sim: &mut Sim, squad: &mut Squad, seconds: f32) -> Option<f32> {
    for _ in 0..(seconds / TICK) as usize {
        let input = stand(sim);
        squad.tick(sim, HUMAN, input);
        if told(squad).iter().any(|(s, w)| s == "WaitFor" && *w == "done") {
            return Some(sim.time);
        }
    }
    None
}

#[test]
fn a_code_given_on_an_elite_teams_way_to_its_wait_releases_it_when_it_comes() {
    let (mut sim, mut squad) = far_wait(true, &LONG_WAY);
    squad.others[0].ai = RainbowAi::Elite;
    go(&mut sim, &mut squad, 1.0);
    squad.give_go_code(&sim, 0);
    let given = sim.time;
    let came = until_wait_done(&mut sim, &mut squad, 90.0).expect("the wait never ended");
    assert!(came - given > GO_CODE_WINDOW, "the team came {} s after the code, inside the window", came - given);
}

#[test]
fn with_the_rule_off_a_wait_needs_a_code_given_after_it_began() {
    let (mut sim, mut squad) = far_wait(false, &LONG_WAY);
    go(&mut sim, &mut squad, 1.0);
    squad.give_go_code(&sim, 0);
    assert!(until_wait_done(&mut sim, &mut squad, 60.0).is_none(), "an early code released the wait");
    assert_eq!(squad.others[0].team.current(), Some(&Step::WaitFor { code: 0 }));
    // One given while it waits does
    squad.give_go_code(&sim, 0);
    assert!(until_wait_done(&mut sim, &mut squad, 2.0).is_some());
}

#[test]
fn a_team_already_waiting_goes_the_tick_the_code_is_given() {
    let (mut sim, mut squad) = far_wait(true, &LONG_WAY);
    // It comes to the wait, and waits for Alpha
    assert!(until_wait_done(&mut sim, &mut squad, 60.0).is_none());
    assert_eq!(squad.others[0].team.current(), Some(&Step::WaitFor { code: 0 }));
    squad.give_go_code(&sim, 0);
    assert!(until_wait_done(&mut sim, &mut squad, 2.0 * TICK + 0.001).is_some(), "it did not go at once");
}

#[test]
fn a_code_given_before_the_team_set_out_does_not_release_its_next_wait() {
    let (mut sim, mut squad) = far_wait(true, &LONG_WAY);
    // The team keeps to the player while Alpha is given, and sets out ten seconds later
    squad.others[0].team.follow = true;
    go(&mut sim, &mut squad, 1.0);
    squad.give_go_code(&sim, 0);
    go(&mut sim, &mut squad, 10.0);
    squad.others[0].team.follow = false;
    assert!(until_wait_done(&mut sim, &mut squad, 60.0).is_none(), "a code from before it set out released the wait");
    assert_eq!(squad.others[0].team.current(), Some(&Step::WaitFor { code: 0 }));
}

#[test]
fn one_alpha_does_not_release_the_teams_next_wait_on_alpha() {
    let steps = [Step::Mode(RoeMode::SilentEngage), Step::Speed(RoeSpeed::Cautious), Step::MoveTo { at: [-300.0, 0.0, 100.0], flag: 0 }, Step::WaitFor { code: 0 },
        Step::MoveTo { at: [300.0, 0.0, 100.0], flag: 0 }, Step::MoveTo { at: [300.0, 0.0, -200.0], flag: 0 }, Step::MoveTo { at: [-300.0, 0.0, -200.0], flag: 0 }, Step::WaitFor { code: 0 }];
    let (mut sim, mut squad) = far_wait(true, &steps);
    assert!(until_wait_done(&mut sim, &mut squad, 40.0).is_none());
    squad.give_go_code(&sim, 0);
    let first = until_wait_done(&mut sim, &mut squad, 3.0).expect("the first wait did not end");
    // On to the second wait, which it reaches more than five seconds on
    for _ in 0..(90.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if squad.others[0].team.cur.as_ref().is_some_and(|r| matches!(r.item.step, Step::WaitFor { .. }) && r.arrived.is_some()) {
            break;
        }
    }
    assert!(squad.others[0].team.cur.is_some(), "the second wait was released on arrival");
    assert!(sim.time - first > GO_CODE_WINDOW, "the second wait came too soon to test");
    go(&mut sim, &mut squad, 3.0);
    assert_eq!(squad.others[0].team.current(), Some(&Step::WaitFor { code: 0 }), "Alpha released a wait the team set out for after it");
    assert_eq!(told(&squad).iter().filter(|(s, w)| s == "WaitFor" && *w == "done").count(), 1);
}

#[test]
fn waitfor_minus_one_goes_at_once_and_says_done() {
    let (mut sim, mut squad) = far_wait(true, &[Step::WaitFor { code: -1 }, Step::MoveTo { at: [-300.0, 0.0, 0.0], flag: 0 }]);
    go(&mut sim, &mut squad, 1.0);
    assert!(told(&squad).iter().any(|(s, w)| s == "WaitFor" && *w == "done"), "{:?}", told(&squad));
    assert!(!told(&squad).iter().any(|(s, w)| s == "WaitFor" && *w == "skipped"));
}

// ---- A fallen leader's step goes on with the next, and the plan's end (`leader_carries`)

/// Put `slot` down for good
fn fell(sim: &mut Sim, slot: usize) {
    sim.players[slot].hp = 0.0;
    sim.players[slot].respawn_at = Some(1e9);
}

/// A team of three on `steps` with the rule `on`, run `lead_in` seconds
fn three_on(on: bool, steps: &[Step], lead_in: f32) -> (Sim, Squad) {
    let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -200.0), steps);
    sim.leader_carries = on;
    go(&mut sim, &mut squad, lead_in);
    (sim, squad)
}

#[test]
fn a_plan_teams_new_leader_carries_on_the_step_it_was_on() {
    for on in [true, false] {
        let (mut sim, mut squad) = three_on(on, &[mv(-300.0, 250.0)], 1.0);
        let t = &mut squad.others[0];
        let first = t.members[0].slot;
        // The fallen leader had gone no nearer for most of the patience the step has
        let now = sim.time;
        let r = t.team.cur.as_mut().expect("the step is under way");
        r.best = 100.0;
        r.best_at = now - (LEG_PATIENCE - 0.5);
        fell(&mut sim, first);
        go(&mut sim, &mut squad, 25.0);
        let t = &squad.others[0];
        let done = told(&squad).iter().filter(|(s, w)| s == "MoveTo" && *w == "done").count();
        if on {
            assert_eq!(done, 1, "{:?}", told(&squad));
            assert!(!told(&squad).iter().any(|(_, w)| *w == "skipped"), "{:?}", detail_of(&squad, "skipped"));
            assert!(flat(sim.players[t.up(&sim)[0]].player.pos, [-300.0, 0.0, 250.0]) < 120.0);
        } else {
            assert!(detail_of(&squad, "skipped").iter().any(|d| d.contains("no headway")), "the old way gave the step up: {:?}", told(&squad));
        }
    }
}

#[test]
fn a_new_leader_at_a_wait_keeps_waiting_and_a_code_in_its_window_still_releases_it() {
    let (mut sim, mut squad) = three_on(true, &[mv(-300.0, 100.0), Step::WaitFor { code: 0 }, mv(300.0, 100.0)], 14.0);
    assert_eq!(squad.others[0].team.current(), Some(&Step::WaitFor { code: 0 }));
    let set_out = squad.others[0].team.set_out;
    let arrived = squad.others[0].team.cur.as_ref().and_then(|r| r.arrived);
    assert!(arrived.is_some());
    let first = squad.others[0].members[0].slot;
    fell(&mut sim, first);
    go(&mut sim, &mut squad, 3.0);
    let t = &squad.others[0];
    assert_eq!(t.team.current(), Some(&Step::WaitFor { code: 0 }), "the wait went on");
    assert_eq!((t.team.set_out, t.team.cur.as_ref().and_then(|r| r.arrived)), (set_out, arrived), "the wait began when the fallen leader's did");
    assert_eq!(t.line(&sim, None).action, "WAIT-A");
    // A code given now, inside the window, releases it
    squad.give_go_code(&sim, 0);
    go(&mut sim, &mut squad, 12.0);
    assert!(flat(sim.players[squad.others[0].up(&sim)[0]].player.pos, [300.0, 0.0, 100.0]) < 120.0);
    assert_eq!(told(&squad).iter().filter(|(s, w)| s == "WaitFor" && *w == "done").count(), 1);
}

#[test]
fn two_members_down_on_one_tick_the_third_leads_at_once() {
    let (mut sim, mut squad) = three_on(true, &[mv(-300.0, 250.0)], 1.0);
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    fell(&mut sim, slots[0]);
    fell(&mut sim, slots[1]);
    assert_eq!(squad.others[0].up(&sim), [slots[2]]);
    go(&mut sim, &mut squad, 0.2);
    assert!(squad.others[0].team.current().is_some(), "the step is still under way");
    go(&mut sim, &mut squad, 25.0);
    assert!(flat(sim.players[slots[2]].player.pos, [-300.0, 0.0, 250.0]) < 120.0, "{:?}", sim.players[slots[2]].player.pos);
    assert_eq!(told(&squad).iter().filter(|(s, w)| s == "MoveTo" && *w == "done").count(), 1);
}

#[test]
fn a_team_whose_plan_ends_stands_its_members_follow_and_fight_and_it_says_waiting() {
    let (mut sim, mut squad) = three_on(true, &[mv(-300.0, 100.0)], 25.0);
    let t = &squad.others[0];
    assert!(t.team.queue.is_empty() && t.team.current().is_none());
    assert_eq!(t.line(&sim, None).action, "WAITING");
    let before = told(&squad).len();
    // It stands where the last step left it, and a fallen leader changes nothing of that
    let first = t.members[0].slot;
    let stood = sim.players[first].player.pos;
    go(&mut sim, &mut squad, 3.0);
    assert!(flat(sim.players[first].player.pos, stood) < 40.0);
    fell(&mut sim, first);
    go(&mut sim, &mut squad, 6.0);
    let t = &squad.others[0];
    assert_eq!(t.line(&sim, None).action, "WAITING");
    assert_eq!(told(&squad).len(), before, "no step began or ended");
    for s in t.up(&sim) {
        assert!(flat(sim.players[s].player.pos, stood) < 450.0, "a member followed");
    }
    // A terrorist in sight is taken as a target by the team with its plan over
    sim.npcs.push(terrorist_at([stood[0] + 250.0, 0.0, stood[2]]));
    let mut fought = false;
    for _ in 0..(8.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        fought |= squad.others[0].members.iter().any(|m| m.target() == Some(0));
    }
    assert!(fought, "no one of the team took the terrorist as its target");
}

/// A plan made by the planning map's own edits (add, insert after the selected, delete) is what an
/// AI team runs: it goes through the waypoints in the edited order and not to the deleted one
#[test]
fn an_ai_team_runs_the_plan_the_planning_map_edits_made() {
    use crate::plan::edit::{self, Router};
    struct Straight;
    impl Router for Straight {
        fn route(&mut self, _: V3, _: V3) -> Option<Vec<V3>> {
            Some(Vec::new())
        }
    }
    let mut team = crate::plan::Team { number: 1, starts: Vec::new(), steps: Vec::new(), orders: Vec::new(), has_plan: false };
    let mut pts = edit::chain(&team);
    let p = |x: f32, z: f32| [x, 0.0, z];
    // A, then C after it, then B inserted after A (selected 0), then D after the last and deleted
    edit::add(&mut pts, None, p(-300.0, -200.0), &mut Straight);
    edit::add(&mut pts, Some(0), p(200.0, 200.0), &mut Straight);
    assert_eq!(edit::add(&mut pts, Some(0), p(-300.0, 200.0), &mut Straight), Some(1));
    let d = edit::add(&mut pts, None, p(400.0, -200.0), &mut Straight).unwrap();
    assert_eq!(edit::delete(&mut pts, d, true, &mut Straight), edit::Deleted::Gone(Some(2)));
    edit::store(&mut team, &pts);
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &team.orders);
    go(&mut sim, &mut squad, 20.0);
    let t = &squad.others[0];
    assert!(flat(lead(&sim, t), [200.0, 0.0, 200.0]) < 120.0, "{:?}", lead(&sim, t));
    assert_eq!(told(&squad).iter().filter(|(s, w)| s == "MoveTo" && *w == "done").count(), 3);
}

// The player's own team: its plan goes on as the player walks it, a point passed once the feet
// come within 325 of it (3D), so a team taken over by the AI carries on from there and does not
// walk back to points the player has left behind
#[test]
fn the_players_walk_passes_his_teams_points_within_325() {
    let (_sim, mut squad) = room(0);
    squad.set_plan(0, &[Step::Mode(RoeMode::Recon), Step::Speed(RoeSpeed::Blitz), mv(0.0, 0.0), Step::WaitFor { code: -1 }, mv(1000.0, 0.0), mv(2000.0, 0.0)], true);
    let codes = [f32::NEG_INFINITY; 4];
    // At the start: the ROE lines are taken, the start point passed, the unnamed wait dropped
    squad.team.player_cursor([0.0, 0.0, 0.0], &codes, 0.0, true);
    assert_eq!((squad.team.mode, squad.team.speed), (RoeMode::Recon, RoeSpeed::Blitz));
    assert_eq!(squad.team.queue.front().map(|q| q.step.clone()), Some(mv(1000.0, 0.0)));
    // 326 short of the next point: not passed; 324 short, counting the height too: passed
    squad.team.player_cursor([674.0, 0.0, 0.0], &codes, 1.0, true);
    assert_eq!(squad.team.queue.len(), 2);
    squad.team.player_cursor([700.0, 150.0, 0.0], &codes, 2.0, true);
    assert_eq!(squad.team.queue.len(), 2, "300 across and 150 up is 335 away");
    squad.team.player_cursor([700.0, 100.0, 0.0], &codes, 3.0, true);
    assert_eq!(squad.team.queue.front().map(|q| q.step.clone()), Some(mv(2000.0, 0.0)));
    // A wait for a go code holds the cursor until the code is given
    squad.set_plan(0, &[mv(0.0, 0.0), Step::WaitFor { code: 0 }, mv(1000.0, 0.0)], true);
    squad.team.player_cursor([0.0, 0.0, 0.0], &codes, 5.0, true);
    assert_eq!(squad.team.queue.front().map(|q| q.step.clone()), Some(Step::WaitFor { code: 0 }));
    squad.team.player_cursor([0.0, 0.0, 0.0], &[6.0, f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY], 6.5, true);
    assert_eq!(squad.team.queue.front().map(|q| q.step.clone()), Some(mv(1000.0, 0.0)));
}

// A room step on the plan of the team he leads: a grenade or a breach is handed to the team, which
// does it as it does his orders, and the plan goes on at once; a room clear is only passed
#[test]
fn a_plans_breach_or_grenade_goes_to_the_team_he_leads_and_his_plan_goes_on() {
    let next = mv(1000.0, 0.0);
    let start = |sim: &Sim| Step::MoveTo { at: sim.players[HUMAN].player.pos, flag: 0 };
    for step in [Step::BreachDoor { at: [400.0, 0.0, 0.0], n: -1 }, Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at: [400.0, 0.0, 0.0] }] {
        let (mut sim, mut squad) = room(1);
        squad.set_plan(0, &[start(&sim), step.clone(), next.clone()], true);
        squad.run_team(&mut sim, Some(HUMAN), [f32::NEG_INFINITY; 4]);
        assert_eq!(squad.team.current_point().map(|p| p.at[0]), Some(1000.0), "{step:?}: the plan waits for it");
        let given = squad.team.cur.iter().map(|r| &r.item).chain(&squad.team.queue).any(|q| q.order && q.step == step)
            || told(&squad).iter().any(|(_, what)| *what == "done" || *what == "skipped");
        assert!(given, "{step:?} was not given to the team");
    }
    let (mut sim, mut squad) = room(1);
    squad.set_plan(0, &[start(&sim), Step::ClearRoom { at: [400.0, 0.0, 0.0] }, next.clone()], true);
    squad.run_team(&mut sim, Some(HUMAN), [f32::NEG_INFINITY; 4]);
    assert_eq!(squad.team.queue.iter().map(|q| q.step.clone()).collect::<Vec<_>>(), [next]);
}

// A grenade or breach of his plan handed to his team keeps its go code (the original dropped it: its own bug,
// fixed by default)
#[test]
fn a_handed_breach_or_grenade_keeps_its_go_code() {
    let next = mv(1000.0, 0.0);
    let start = |sim: &Sim| Step::MoveTo { at: sim.players[HUMAN].player.pos, flag: 0 };
    for step in [Step::BreachDoor { at: [400.0, 0.0, 0.0], n: 2 }, Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: 1, at: [400.0, 0.0, 0.0] }] {
        let (sim, mut squad) = room(1);
        squad.set_plan(0, &[start(&sim), step.clone(), next.clone()], true);
        let feet = sim.players[HUMAN].player.pos;
        let handed = squad.team.player_cursor(feet, &[f32::NEG_INFINITY; 4], sim.time, true);
        assert_eq!(handed, [step.clone()], "{step:?}: handed without its go code");
    }
}

// His walk passes the plan's points whatever his team does: alone, with the team told to hold, and
// while an order of his runs
#[test]
fn his_walk_goes_on_through_the_plan_alone_on_hold_and_while_an_order_runs() {
    let start = |sim: &Sim| Step::MoveTo { at: sim.players[HUMAN].player.pos, flag: 0 };
    let none = [f32::NEG_INFINITY; 4];
    let at = |squad: &Squad| squad.team.current_point().map(|p| p.at[0]);
    let (mut sim, mut squad) = room(0);
    squad.set_plan(0, &[start(&sim), Step::BreachDoor { at: [400.0, 0.0, 0.0], n: 2 }, mv(1000.0, 0.0)], true);
    squad.run_team(&mut sim, Some(HUMAN), none);
    assert_eq!(at(&squad), Some(1000.0), "alone");
    assert!(squad.team.queue.iter().all(|q| !q.order), "no one to breach the door");
    let (mut sim, mut squad) = room(1);
    squad.set_plan(0, &[start(&sim), mv(1000.0, 0.0)], true);
    squad.order = Order::Hold;
    squad.run_team(&mut sim, Some(HUMAN), none);
    assert_eq!(at(&squad), Some(1000.0), "the team holds");
    let (mut sim, mut squad) = room(1);
    squad.set_plan(0, &[start(&sim), mv(1000.0, 0.0)], true);
    squad.team.cur = Some(Running::new(Queued { step: Step::ClearRoom { at: [300.0, 0.0, 300.0] }, order: true, search: false }, sim.time));
    squad.run_team(&mut sim, Some(HUMAN), none);
    assert_eq!(at(&squad), Some(1000.0), "an order runs");
}

// The point the HUD names while a team waits at it is that point, with its word, and a skip then
// gives up the wait and no more
#[test]
fn a_team_waiting_at_a_point_is_at_that_point_until_its_code() {
    let (_sim, mut squad) = room(0);
    squad.set_plan(0, &[mv(0.0, 0.0), Step::WaitFor { code: 0 }, mv(1000.0, 0.0)], true);
    squad.team.player_cursor([0.0; 3], &[f32::NEG_INFINITY; 4], 1.0, true);
    let point = squad.team.current_point().expect("the point waited at");
    assert_eq!((point.at[0], point.action), (0.0, Some(crate::waypoint::ActionWord::Wait(0))));
    assert!(squad.team.skip_point());
    assert_eq!(squad.team.current_point().map(|p| p.at[0]), Some(1000.0));
}

// An order of the player's waiting or under way at the front of the queue (open and clear a door)
// does not hold his walk up: the plan's points behind it are passed as he goes by them, and the
// order stays (BT02 run 2026-12-14: the cursor stood at a point he passed while his orders ran,
// and the team walked back to it when he began watching)
#[test]
fn the_players_own_orders_do_not_hold_up_his_walk_through_the_plan() {
    let (_sim, mut squad) = room(0);
    squad.set_plan(0, &[mv(0.0, 0.0), mv(1000.0, 0.0), mv(2000.0, 0.0)], true);
    let codes = [f32::NEG_INFINITY; 4];
    squad.team.player_cursor([0.0, 0.0, 0.0], &codes, 0.0, true);
    let order = Queued { step: Step::ClearRoom { at: [500.0, 0.0, 500.0] }, order: true, search: false };
    squad.team.queue.push_front(order.clone());
    squad.team.player_cursor([1000.0, 0.0, 0.0], &codes, 1.0, true);
    assert_eq!(squad.team.queue.iter().map(|q| q.step.clone()).collect::<Vec<_>>(), [order.step.clone(), mv(2000.0, 0.0)]);
}

// A post on the player's own plan (Cover, Defend, Snipe): the cursor waits until his feet are
// within 325 of the post, then the post's code comes (at once when it names none, else when the
// code is given) and the cursor passes it the tick after
#[test]
fn the_players_walk_passes_a_post_once_he_is_there_and_its_code_came() {
    let (_sim, mut squad) = room(0);
    let none = [f32::NEG_INFINITY; 4];
    for post in [Step::Cover { at: [1000.0, 0.0, 0.0], watch: [1500.0, 0.0, 0.0], code: -1 }, Step::Defend { at: [1000.0, 0.0, 0.0], code: -1 }, Step::Snipe { at: [1000.0, 0.0, 0.0], target: [1500.0, 0.0, 0.0], code: -1 }] {
        squad.set_plan(0, &[mv(0.0, 0.0), post.clone(), mv(2000.0, 0.0)], true);
        squad.team.player_cursor([0.0, 0.0, 0.0], &none, 0.0, true);
        assert_eq!(squad.team.queue.front().map(|q| q.step.clone()), Some(post.clone()), "not there yet");
        squad.team.player_cursor([800.0, 0.0, 0.0], &none, 1.0, true);
        squad.team.player_cursor([800.0, 0.0, 0.0], &none, 1.1, true);
        assert_eq!(squad.team.queue.front().map(|q| q.step.clone()), Some(mv(2000.0, 0.0)), "{post:?} not passed");
    }
    // With a code: held until it is given
    let post = Step::Defend { at: [1000.0, 0.0, 0.0], code: 2 };
    squad.set_plan(0, &[mv(0.0, 0.0), post.clone(), mv(2000.0, 0.0)], true);
    squad.team.player_cursor([0.0, 0.0, 0.0], &none, 10.0, true);
    for t in [11.0, 12.0, 13.0] {
        squad.team.player_cursor([1000.0, 0.0, 0.0], &none, t, true);
    }
    assert_eq!(squad.team.queue.front().map(|q| q.step.clone()), Some(post));
    let given = [f32::NEG_INFINITY, f32::NEG_INFINITY, 13.5, f32::NEG_INFINITY];
    squad.team.player_cursor([1000.0, 0.0, 0.0], &given, 13.6, true);
    squad.team.player_cursor([1000.0, 0.0, 0.0], &given, 13.7, true);
    assert_eq!(squad.team.queue.front().map(|q| q.step.clone()), Some(mv(2000.0, 0.0)));
}

// A post's spots, as the original lays them: with the post's way d along +z, one body radius
// back and aside for a member first in rank after a player leader, else rows of 150 back and
// 150 aside, alternate sides; a Defend goes straight back unless it is one of the first two of
// more than two
#[test]
fn a_posts_members_take_the_spots_and_facings_the_original_gives() {
    let d = [0.0, 1.0];
    let at = |k, m, defend, leader| post_spot([0.0, 0.0, 0.0], d, k, m, defend, leader).0;
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01;
    assert!(near(at(0, 3, false, true), [0.0, 0.0]));
    assert!(near(at(0, 3, false, false), [-36.25, -36.25]));
    assert!(near(at(1, 3, false, false), [-150.0, -150.0]));
    assert!(near(at(2, 3, false, false), [150.0, -150.0]));
    assert!(near(at(3, 4, false, false), [-300.0, -300.0]));
    // Defend: straight back for two members (measured), aside for the first two of more
    assert!(near(at(1, 2, true, false), [0.0, -150.0]));
    assert!(near(at(1, 3, true, false), [-150.0, -150.0]));
    assert!(near(at(3, 4, true, false), [0.0, -300.0]));
    // Facing: a Defend's second of two looks back along -d (measured); a Cover fans by pi/(m+1)
    let face = |k, m, defend| post_spot([0.0, 0.0, 0.0], d, k, m, defend, false).1;
    assert!(near(face(1, 2, true), [0.0, -1.0]));
    assert!(near(face(0, 3, false), [0.0, 1.0]));
    let f = face(1, 3, false);
    assert!((f[0].atan2(f[1]).abs() - std::f32::consts::FRAC_PI_4).abs() < 0.01, "{f:?}");
    let f = face(2, 3, false);
    assert!((f[0].atan2(f[1]).abs() - std::f32::consts::FRAC_PI_4).abs() < 0.01, "{f:?}");
    assert!(face(1, 3, false)[0] * face(2, 3, false)[0] < 0.0, "the two fan to opposite sides");
}

// A Snipe's spots: the first listed takes the post when he is the leader, else one body back and
// aside; the rest go 100 back per pair, a shooter 270 aside, a guard 135, alternate sides
#[test]
fn a_snipes_members_take_the_spots_the_original_gives() {
    let d = [0.0, 1.0];
    let at = |k, shooter, leader| snipe_spot([0.0, 0.0, 0.0], d, k, shooter, leader);
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01;
    assert!(near(at(0, true, true), [0.0, 0.0]));
    assert!(near(at(0, true, false), [-36.25, -36.25]));
    assert!(near(at(1, true, false), [-270.0, -100.0]));
    assert!(near(at(2, false, false), [135.0, -100.0]));
    assert!(near(at(3, false, true), [-135.0, -200.0]));
}

// Who shoots a Snipe: members with a loaded sniper-held primary, by Sniper skill; with none, up
// to one (three or fewer members) or two with any loaded primary, then any loaded secondary; the
// rest guard, in the team's order
#[test]
fn a_snipes_shooters_are_its_snipers_by_skill_then_any_loaded_gun() {
    let c = |slot, primary: Option<(bool, bool)>, secondary, skill| SnipeHand { slot, primary, secondary, skill };
    let list = snipe_list(&[c(1, Some((true, false)), false, 90), c(2, Some((true, true)), false, 40), c(3, Some((true, true)), false, 70)]);
    assert_eq!(list, vec![(3, true), (2, true), (1, false)]);
    // Every member a sniper: the least skilled of them guards
    let list = snipe_list(&[c(1, Some((true, true)), false, 50), c(2, Some((true, true)), false, 80)]);
    assert_eq!(list, vec![(2, true), (1, false)]);
    // No sniper: loaded primaries by skill; the cap (one for three or fewer) stops only adding at
    // the end, never a better one going in ahead
    let list = snipe_list(&[c(1, Some((true, false)), false, 30), c(2, Some((false, false)), true, 99), c(3, Some((true, false)), false, 60)]);
    assert_eq!(list, vec![(3, true), (1, true), (2, false)]);
    let list = snipe_list(&[c(1, Some((true, false)), false, 60), c(2, Some((false, false)), true, 99), c(3, Some((true, false)), false, 30)]);
    assert_eq!(list, vec![(1, true), (2, false), (3, false)]);
    // No loaded primary: a loaded secondary
    let list = snipe_list(&[c(1, Some((false, false)), false, 30), c(2, None, true, 10)]);
    assert_eq!(list, vec![(2, true), (1, false)]);
}

// Gathered at a Snipe post, the members go to their spots behind it
#[test]
fn a_snipe_teams_members_take_their_spots_behind_the_post() {
    let step = Step::Snipe { at: [-200.0, 0.0, 100.0], target: [300.0, 0.0, 100.0], code: 1 };
    let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -200.0), &[step]);
    go(&mut sim, &mut squad, 15.0);
    let t = &squad.others[0];
    let spots = &t.team.cur.as_ref().expect("still at the post").spots;
    assert_eq!(spots.len(), 2, "{spots:?}");
    for s in spots {
        assert!(s.at[0] < -200.0 - 50.0, "a spot is not behind the post: {:?}", s.at);
        assert!(s.face[0] < s.at[0], "a guard faces away from the target: {:?}", s);
        assert!(flat(sim.players[s.slot].player.pos, s.at) < 60.0, "member {} is not at its spot", s.slot);
    }
}

/// A player's team of `mates` at a post of its plan where the player stands, by the original's plan rules
fn players_post(mates: usize, step: Step, elite: bool) -> (Sim, Squad) {
    let (mut sim, mut squad) = room(mates);
    sim.plan_execution = true;
    if elite {
        squad.set_ai(crate::sim::squad::RainbowAi::Elite, 7);
    }
    sim.players[HUMAN].player.pos = [-200.0, 0.0, 100.0];
    squad.set_plan(0, &[step], true);
    (sim, squad)
}

#[test]
fn the_team_the_player_leads_takes_its_cover_spots_till_the_code() {
    let at = [-200.0, 0.0, 100.0];
    let step = Step::Cover { at, watch: [300.0, 0.0, 100.0], code: 0 };
    for elite in [false, true] {
        let (mut sim, mut squad) = players_post(2, step.clone(), elite);
        go(&mut sim, &mut squad, 12.0);
        // The player is left out of the men's count, so the first of them stands beside the post and the next behind it
        let men: Vec<usize> = squad.members.iter().map(|m| m.slot).collect();
        for (k, m) in men.into_iter().enumerate() {
            let (want, _) = post_spot(at, [1.0, 0.0], k, 2, false, false);
            let got = sim.players[m].player.pos;
            assert!(flat(got, [want[0], 0.0, want[1]]) < 60.0, "elite {elite}: man {k} at {got:?}, spot {want:?}");
        }
        assert_eq!(squad.team.queue.len(), 1, "elite {elite}: the step waits for its code");
        squad.go_codes[0] = sim.time;
        go(&mut sim, &mut squad, 6.0);
        assert!(squad.team.queue.is_empty() && squad.team.at_post.is_none(), "elite {elite}: {:?}", squad.team.queue);
        let near = squad.members.iter().all(|m| flat(sim.players[m.slot].player.pos, at) < 200.0);
        assert!(near, "elite {elite}: the men do not follow again");
    }
}

/// The way each of `slot`'s looks went over `seconds`, sampled each second, and how often he began to look around
fn watched(sim: &mut Sim, squad: &mut Squad, slot: usize, seconds: usize) -> (Vec<f32>, usize) {
    let (mut yaws, mut looks, mut last) = (Vec::new(), 0, None);
    for _ in 0..seconds {
        go(sim, squad, 1.0);
        yaws.push(crate::sim::dequantize(sim.players[slot].look.0));
        let now = sim.players[slot].look_around;
        looks += usize::from(now.is_some() && now != last);
        last = now;
    }
    (yaws, looks)
}

/// Whether two of `yaws` are the opposite way from each other
fn turned_about(yaws: &[f32]) -> bool {
    yaws.iter().any(|&a| yaws.iter().any(|&b| (((a - b).rem_euclid(360.0)) - 180.0).abs() < 15.0))
}

#[test]
fn a_lone_defender_turns_about_and_looks_around() {
    let at = [-200.0, 0.0, 100.0];
    let step = Step::Defend { at, code: 0 };
    for elite in [false, true] {
        let (mut sim, mut squad) = players_post(1, step.clone(), elite);
        let slot = squad.members[0].slot;
        go(&mut sim, &mut squad, 6.0);
        let (yaws, looks) = watched(&mut sim, &mut squad, slot, 40);
        assert!(turned_about(&yaws), "player's team, elite {elite}: {yaws:?}");
        assert!(looks >= 2, "player's team, elite {elite}: {looks}");

        let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), std::slice::from_ref(&step));
        sim.plan_execution = true;
        if elite {
            squad.set_ai(crate::sim::squad::RainbowAi::Elite, 7);
        }
        let slot = squad.others[0].members[0].slot;
        go(&mut sim, &mut squad, 12.0);
        let (yaws, looks) = watched(&mut sim, &mut squad, slot, 40);
        assert!(turned_about(&yaws), "AI team, elite {elite}: {yaws:?}");
        assert!(looks >= 2, "AI team, elite {elite}: {looks}");
    }
}

/// Run until the men at the post have their look timers, and say which team it is: the player's or the AI's
fn at_a_post(player: bool, mates: usize, step: &Step) -> (Sim, Squad) {
    let (mut sim, mut squad) = if player {
        players_post(mates, step.clone(), false)
    } else {
        let (mut sim, squad) = two_teams(0, mates, (-300.0, -200.0), std::slice::from_ref(step));
        sim.plan_execution = true;
        (sim, squad)
    };
    for _ in 0..(20.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        if post_of(&squad, player).is_some_and(|r| !r.looks.is_empty()) {
            return (sim, squad);
        }
    }
    panic!("player {player}: nobody looks about at the post");
}

fn post_of(squad: &Squad, player: bool) -> Option<&Running> {
    if player { squad.team.at_post.as_deref() } else { squad.others[0].team.cur.as_ref() }
}

/// One tick of the looking about alone, at the post as it stands
fn look_once(sim: &mut Sim, squad: &mut Squad, player: bool) -> (f32, Option<f32>) {
    let t = if player { squad } else { &mut squad.others[0] };
    let mut up: Vec<usize> = t.members.iter().map(|m| m.slot).collect();
    let mut r = if player {
        up.insert(0, HUMAN);
        *t.team.at_post.take().expect("at a post")
    } else {
        t.team.cur.take().expect("at a post")
    };
    t.look_about(sim, &up, &mut r);
    let timers = (r.looks[0].1, r.turn.map(|turn| turn.0));
    if player {
        t.team.at_post = Some(Box::new(r));
    } else {
        t.team.cur = Some(r);
    }
    timers
}

#[test]
fn a_man_on_a_post_first_looks_after_a_draw_of_his_own_and_his_timers_run_only_while_he_is_there_and_at_peace() {
    let step = Step::Defend { at: [-200.0, 0.0, 100.0], code: 0 };
    for player in [true, false] {
        let (mut sim, mut squad) = at_a_post(player, 1, &step);
        let r = post_of(&squad, player).unwrap();
        let (look, turn) = (r.looks[0].1, r.turn.expect("a lone defender").0);
        assert!(look > -TICK && look <= 6.0, "player {player}: the first look {look}");
        assert!(turn > 3.0 - 2.0 * TICK && turn <= 7.0, "player {player}: the first turn {turn}");
        assert!(!r.turn.unwrap().1, "player {player}: he starts on his facing");

        let slot = r.looks[0].0;
        let before = look_once(&mut sim, &mut squad, player);
        let after = look_once(&mut sim, &mut squad, player);
        assert!(after.1.unwrap() < before.1.unwrap(), "player {player}: the turn timer runs");

        let home = sim.players[slot].player.pos;
        sim.players[slot].player.pos = [400.0, 0.0, -400.0];
        assert_eq!(look_once(&mut sim, &mut squad, player), after, "player {player}: off his spot");
        sim.players[slot].player.pos = home;

        let t = if player { &mut squad } else { &mut squad.others[0] };
        let m = t.members.iter_mut().find(|m| m.slot == slot).unwrap();
        (m.may_fight, m.target) = (true, Some(super::super::Held { npc: 0, aim: [0.0; 3], seen_at: sim.time }));
        assert_eq!(look_once(&mut sim, &mut squad, player), after, "player {player}: in a fight");
        let t = if player { &mut squad } else { &mut squad.others[0] };
        t.members.iter_mut().find(|m| m.slot == slot).unwrap().target = None;

        let t = if player { &mut squad } else { &mut squad.others[0] };
        let r = if player { t.team.at_post.as_deref_mut() } else { t.team.cur.as_mut() }.unwrap();
        r.turn.as_mut().unwrap().0 = 0.0;
        sim.players[slot].look_around = None;
        r.looks[0].1 = 10.0;
        let (_, turn) = look_once(&mut sim, &mut squad, player);
        assert!(turn.unwrap() >= 3.0 && turn.unwrap() <= 8.0, "player {player}: a later turn {turn:?}");
        assert!(post_of(&squad, player).unwrap().turn.unwrap().1, "player {player}: he has turned about");
    }
}

#[test]
fn the_man_the_player_plays_is_listed_last_at_a_snipe_and_never_shoots() {
    let step = Step::Snipe { at: [-200.0, 0.0, 100.0], target: [300.0, 0.0, 100.0], code: 0 };
    let (mut sim, mut squad) = players_post(3, step, false);
    go(&mut sim, &mut squad, 12.0);
    let entries = &squad.team.snipe().expect("the list").entries;
    let listed: Vec<(usize, bool)> = entries.iter().map(|e| (e.slot, e.shooter)).collect();
    assert_eq!(listed.len(), 4, "{listed:?}");
    assert_eq!(listed[3], (HUMAN, false), "{listed:?}");
    // Three men and no sniper rifle: one shoots, the player counting for nothing
    assert_eq!(listed.iter().filter(|e| e.1).count(), 1, "{listed:?}");
}

#[test]
fn an_order_of_the_players_leaves_his_men_their_places_at_a_post() {
    let step = Step::Cover { at: [-200.0, 0.0, 100.0], watch: [300.0, 0.0, 100.0], code: 0 };
    for order in [Order::Hold, Order::Go { point: [300.0, 0.0, -300.0], reached: false }] {
        let (mut sim, mut squad) = players_post(2, step.clone(), false);
        go(&mut sim, &mut squad, 12.0);
        let spots = squad.team.at_post.as_ref().expect("at the post").spots.clone();
        assert_eq!(spots.len(), 2);
        squad.order = order;
        go(&mut sim, &mut squad, 1.0);
        assert_eq!(squad.team.at_post.as_ref().map(|r| r.spots.len()), Some(2), "{order:?}");
        squad.order = Order::Follow;
        go(&mut sim, &mut squad, 12.0);
        for s in spots {
            assert!(flat(sim.players[s.slot].player.pos, s.at) < 60.0, "{order:?}: man {} is not back on his spot", s.slot);
        }
    }
}

#[test]
fn held_a_man_on_his_spot_goes_on_looking_and_nobody_walks_to_one() {
    let step = Step::Cover { at: [-200.0, 0.0, 100.0], watch: [300.0, 0.0, 100.0], code: 0 };
    let (mut sim, mut squad) = players_post(2, step, false);
    go(&mut sim, &mut squad, 12.0);
    let spots = squad.team.at_post.as_ref().expect("at the post").spots.clone();
    let (stays, off) = (spots[0].slot, spots[1].slot);
    squad.order = Order::Hold;
    let away = [spots[1].at[0] + 300.0, spots[1].at[1], spots[1].at[2]];
    sim.players[off].player.pos = away;
    let timer = |squad: &Squad| squad.team.at_post.as_ref().and_then(|r| r.looks.iter().find(|l| l.0 == stays).map(|l| l.1));
    let before = timer(&squad).expect("his look timer");
    go(&mut sim, &mut squad, 1.0);
    assert_ne!(timer(&squad), Some(before), "the man on his spot stopped looking");
    assert!(timer(&squad).is_some(), "his place on the post is gone");
    let (_, looks) = watched(&mut sim, &mut squad, stays, 25);
    assert!(looks > 0, "the man on his spot stopped looking");
    assert!(flat(sim.players[off].player.pos, away) < 60.0, "a held man walked to his spot: {:?}", sim.players[off].player.pos);
}

// Gathered at a Cover post held for its code, the members go to their spots behind it
#[test]
fn a_cover_teams_members_take_their_spots_behind_the_post() {
    let step = Step::Cover { at: [-200.0, 0.0, 100.0], watch: [300.0, 0.0, 100.0], code: 1 };
    let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -200.0), &[step]);
    go(&mut sim, &mut squad, 15.0);
    let t = &squad.others[0];
    let spots = &t.team.cur.as_ref().expect("still at the post").spots;
    assert_eq!(spots.len(), 2, "{spots:?}");
    for s in spots {
        assert!(s.at[0] < -200.0 - 100.0, "a spot is not behind the post: {:?}", s.at);
        assert!(flat(sim.players[s.slot].player.pos, s.at) < 60.0, "member {} is not at its spot", s.slot);
    }
}

/// A team of two at a Cover post held for code 1, by the original's plan rules: the leader at his post, its spots not yet given
fn covering(code: i32) -> (Sim, Squad) {
    let step = Step::Cover { at: [-200.0, 0.0, 100.0], watch: [300.0, 0.0, 100.0], code };
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[step]);
    sim.plan_execution = true;
    for _ in 0..(15.0 / TICK) as usize {
        // Far off, the follower keeps the spots from being given
        let f = squad.others[0].members[1].slot;
        sim.players[f].player.pos = [400.0, 0.0, -400.0];
        go(&mut sim, &mut squad, TICK);
        if squad.others[0].team.cur.as_ref().is_some_and(|r| r.stage == Stage::Post) {
            break;
        }
    }
    let r = squad.others[0].team.cur.as_ref().expect("at the post");
    assert!(r.stage == Stage::Post && !r.handed);
    (sim, squad)
}

fn handed(squad: &Squad) -> bool {
    squad.others[0].team.cur.as_ref().is_some_and(|r| r.handed)
}

/// Puts the second man 100 off the leader, where he counts as gathered
fn close_up(sim: &mut Sim, squad: &Squad) {
    let (l, f) = (squad.others[0].members[0].slot, squad.others[0].members[1].slot);
    let at = sim.players[l].player.pos;
    sim.players[f].player.pos = [at[0], at[1], at[2] - 100.0];
}

// With the original's plan rules a post's spots wait for a man who is in a fight or on a ladder, however near he is
#[test]
fn a_man_in_a_fight_or_on_a_ladder_holds_a_posts_spots() {
    let (mut sim, mut squad) = covering(1);
    close_up(&mut sim, &squad);
    let up: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    squad.others[0].members[1].on_follow = true;
    assert!(squad.others[0].post_gathered(&sim, &up));
    squad.others[0].members[1].target = Some(super::super::Held { npc: 0, aim: [0.0; 3], seen_at: sim.time });
    assert!(!squad.others[0].post_gathered(&sim, &up), "a man in a fight is not gathered");
    squad.others[0].members[1].target = None;
    sim.players[up[1]].ladder = Some(crate::ladder::OnLadder { index: 0, phase: crate::ladder::Phase::On { y: 0.0 }, lateral: 0.0, going_up: true });
    assert!(!squad.others[0].post_gathered(&sim, &up), "a man on a ladder is not gathered");
    sim.players[up[1]].ladder = None;
    go(&mut sim, &mut squad, 2.0 * TICK);
    assert!(handed(&squad));
}

// A man within 120 of his own spot beside the one in front is gathered at a post, though not within 120 of that man
#[test]
fn a_post_gathers_a_man_by_his_spot_beside_the_one_in_front() {
    let (mut sim, mut squad) = covering(1);
    let up: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    squad.others[0].members[1].on_follow = true;
    squad.others[0].members[0].fol.way = None;
    sim.players[up[0]].look.0 = crate::sim::quantize(0.0);
    let at = sim.players[up[0]].player.pos;
    let (spot, side) = follow::formation_spot(&sim, at, 0.0, 0, 2, 1, false, false);
    assert!(side != 1, "{spot:?}");
    let out = |d: f32| [0, 1, 2].map(|k| at[k] + (spot[k] - at[k]) * (120.0 + d) / 120.0);
    sim.players[up[1]].player.pos = out(119.0);
    assert!(squad.others[0].post_gathered(&sim, &up));
    sim.players[up[1]].player.pos = out(121.0);
    assert!(!squad.others[0].post_gathered(&sim, &up));
}

// Its code come, a post with its spots given ends only once no man of it is in a fight
#[test]
fn a_post_ends_when_no_man_of_it_is_in_a_fight() {
    let (mut sim, mut squad) = covering(1);
    close_up(&mut sim, &squad);
    go(&mut sim, &mut squad, 2.0 * TICK);
    assert!(handed(&squad));
    let now = sim.time;
    let t = &mut squad.others[0];
    t.team.cur.as_mut().unwrap().came = Some(now);
    let up: Vec<usize> = t.members.iter().map(|m| m.slot).collect();
    t.members[1].target = Some(super::super::Held { npc: 0, aim: [0.0; 3], seen_at: now });
    assert!(!t.post_over(&sim, &up), "it waits for the fight");
    t.members[1].target = None;
    assert!(t.post_over(&sim, &up));
}

// The walk to a post is a leg of the plan as any other: no clock gives it up, and with no way there the post is held where he is
#[test]
fn the_walk_to_a_post_is_a_plan_leg() {
    let step = Step::Cover { at: [-300.0, 0.0, 250.0], watch: [300.0, 0.0, 250.0], code: 1 };
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[step]);
    sim.plan_execution = true;
    go(&mut sim, &mut squad, 0.5);
    let now = sim.time;
    let r = squad.others[0].team.cur.as_mut().expect("the step is under way");
    r.best = 0.0;
    r.best_at = now - (LEG_PATIENCE + 5.0);
    for _ in 0..(15.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        if squad.others[0].team.cur.as_ref().is_some_and(|r| r.stage == Stage::Post) {
            break;
        }
    }
    assert!(squad.others[0].team.cur.as_ref().is_some_and(|r| r.stage == Stage::Post), "{:?}", told(&squad));
    let at = lead(&sim, &squad.others[0]);
    assert!(flat(at, [-300.0, 0.0, 250.0]) <= 41.25, "{at:?}");
}

// A team's start goes with the team when the player switches to another: the HUD tells a plan
// that is only its start by it (a hunt's team then shows no waypoint), and the cards check each
// team's start by its number
#[test]
fn switching_team_takes_each_teams_start_with_it() {
    let (mut sim, mut squad) = two_teams(1, 2, (200.0, 0.0), &[Step::WaitFor { code: 0 }]);
    let file = |x: f32| crate::sim::squad::StartFile { at: [x, 0.0, 0.0], heading: 0, yaw: 0.0, spots: Vec::new(), places: Vec::new(), seen: Vec::new() };
    squad.start_file = Some(file(10.0));
    squad.others[0].start_file = Some(file(20.0));
    squad.switch_team(&mut sim, HUMAN, 1).expect("switched");
    assert_eq!(squad.team.number, 1);
    assert_eq!(squad.start_file.as_ref().map(|f| f.at[0]), Some(20.0), "team 1's start is the player's now");
    assert_eq!(squad.others[0].start_file.as_ref().map(|f| f.at[0]), Some(10.0), "team 0 keeps its own");
}

fn clear_course() -> (Sim, Squad) {
    use crate::map::{FlashSpace, Portal, Vertex};

    let mut level = crate::demo::map();
    let template = level.rooms.rooms[0].clone();
    level.rooms.rooms.clear();
    for (index, (lo, hi)) in [(-500.0, -180.0), (-180.0, 180.0), (180.0, 500.0)].into_iter().enumerate() {
        let mut room = template.clone();
        room.section_name = (index + 1).to_string();
        room.flash_space = if index == 0 { FlashSpace::Open } else { FlashSpace::Enclosed };
        let bounds = &mut room.sherman_levels[0].tm_with_aabb[0].aabb;
        bounds[0] = lo;
        bounds[3] = hi;
        level.rooms.rooms.push(room);
    }
    for (index, x) in [-180.0, 180.0].into_iter().enumerate() {
        let at = |y, z| Vertex { x, y, z };
        level.portals.portals.push(Portal {
            id: index as u32 + 1,
            name: (index + 1).to_string(),
            coordinates: vec![at(0.0, -160.0), at(0.0, 160.0), at(300.0, 160.0), at(300.0, -160.0)],
            room: index as u32 + 1,
            opposite_room: index as u32 + 2,
        });
    }
    let level = Rc::new(level);
    let world = crate::collision::CollisionWorld::from_map(&level, crate::collision::Params::default());
    let config = crate::sim::Config {
        magazine: 30, ammo: 30, reserve: 90, grenades: 0, speed_scale: 1.0, seed: 1, culling: false,
    };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.god = true;
    assert_eq!(sim.add_player([-380.0, 0.0, 0.0]), Some(HUMAN));
    let mut squad = Squad::new(None);
    squad.enlist(&mut sim, HUMAN, &[[-465.0, 0.0, 0.0]], 1);
    squad.set_plan(0, &[mv(415.0, 0.0)], true);
    (sim, squad)
}

fn clear_calls(sim: &mut Sim, squad: &mut Squad, watched: usize, seconds: f32) -> Vec<usize> {
    let mut calls = Vec::new();
    for _ in 0..(seconds / TICK).round() as usize {
        squad.tick(sim, watched, stand(sim));
        let _ = squad.take_said();
        assert!(squad.take_clear_when_idle(false).is_none());
        while let Some(said) = squad.take_clear_when_idle(true) {
            calls.push(said.speaker);
        }
    }
    calls
}

#[test]
fn room_radio_watched_members_call_clear_in_each_room() {
    let (mut sim, mut squad) = clear_course();
    let mate = squad.members[0].slot;
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    let heard = clear_calls(&mut sim, &mut squad, HUMAN, 22.0);
    assert_eq!(heard.len(), 4, "{:?}", told(&squad));
    for room in heard.chunks_exact(2) {
        assert!(room.contains(&HUMAN) && room.contains(&mate), "{heard:?}");
    }
}

#[test]
fn room_radio_reentry_to_a_cleared_room_is_silent() {
    let (mut sim, mut squad) = clear_course();
    squad.set_plan(0, &[mv(415.0, 0.0), mv(-390.0, 0.0), mv(415.0, 0.0)], true);
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    assert_eq!(clear_calls(&mut sim, &mut squad, HUMAN, 37.0).len(), 4, "{:?}", told(&squad));
    assert_eq!(sim.players[HUMAN].current_room, Some(2));
}

#[test]
fn room_radio_follows_the_team_of_the_man_watched() {
    let (mut sim, mut squad) = clear_course();
    let mut other = squad.sibling();
    let other_slot = other.raise_team(&mut sim, &[[-350.0, 0.0, 125.0]], 0.0)[0];
    other.set_plan(1, &[Step::ClearRoom { at: [-265.0, 0.0, 125.0] }], false);
    squad.add_team(other);
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    let heard = clear_calls(&mut sim, &mut squad, other_slot, 25.0);
    assert!(!heard.is_empty() && heard.iter().all(|&s| s == other_slot), "{heard:?} {:?}", told(&squad));
}

#[test]
fn room_radio_player_led_room_clear_is_silent() {
    let (mut sim, mut squad) = clear_course();
    squad.push_front(Step::ClearRoom { at: [-300.0, 0.0, 0.0] });
    assert!(clear_calls(&mut sim, &mut squad, HUMAN, 8.0).is_empty());
    squad.set_plan(0, &[mv(415.0, 0.0)], true);
    squad.observe(&mut sim, HUMAN).unwrap();
    assert_eq!(clear_calls(&mut sim, &mut squad, HUMAN, 22.0).len(), 4);
}

#[test]
fn room_radio_an_elite_team_calls_each_room_clear_on_a_clear_step_as_the_classic_team_does() {
    let (mut sim, mut squad) = clear_course();
    squad.set_ai(crate::sim::squad::RainbowAi::Elite, 7);
    let mate = squad.members[0].slot;
    squad.set_plan(0, &[Step::ClearRoom { at: [-300.0, 0.0, 0.0] }], true);
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    let heard = clear_calls(&mut sim, &mut squad, HUMAN, 12.0);
    assert_eq!(heard.len(), 2, "{:?}", told(&squad));
    assert!(heard.contains(&HUMAN) && heard.contains(&mate), "{heard:?}");
}

#[test]
fn room_radio_a_room_an_elite_entry_reported_is_not_called_again_by_a_clear_step() {
    let (mut sim, mut squad) = clear_course();
    squad.set_ai(crate::sim::squad::RainbowAi::Elite, 7);
    squad.set_plan(0, &[Step::ClearRoom { at: [-300.0, 0.0, 0.0] }], true);
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    squad.others[0].elite_room_clear(&sim, 1, [HUMAN]);
    let heard = clear_calls(&mut sim, &mut squad, HUMAN, 12.0);
    assert_eq!(heard, vec![HUMAN], "only the entry's own call: {:?}", told(&squad));
}

#[test]
fn room_radio_a_clear_step_that_called_a_room_keeps_a_later_elite_entry_quiet() {
    let (mut sim, mut squad) = clear_course();
    squad.set_ai(crate::sim::squad::RainbowAi::Elite, 7);
    squad.set_plan(0, &[Step::ClearRoom { at: [-300.0, 0.0, 0.0] }], true);
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    let heard = clear_calls(&mut sim, &mut squad, HUMAN, 12.0);
    assert_eq!(heard.len(), 2, "{:?}", told(&squad));
    squad.others[0].elite_room_clear(&sim, 1, [HUMAN]);
    assert!(clear_calls(&mut sim, &mut squad, HUMAN, TICK).is_empty());
}

// Owner 2026-12-16: the team holds until every live man in the room has made his clear call, or the
// classic limit has passed; then the room is cleared
#[test]
fn room_radio_an_elite_entry_waits_for_each_mans_clear_call_or_the_limit() {
    let (mut sim, mut squad) = clear_course();
    squad.set_ai(crate::sim::squad::RainbowAi::Elite, 7);
    let mate = squad.members[0].slot;
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    let team = &mut squad.others[0];
    let at = sim.players[HUMAN].player.pos;
    let enemy = [at[0] + 100.0, at[1], at[2]];
    team.members[0].gunner.face_now(yaw_of(sub(enemy, at)), 0.0);
    sim.npcs.push(terrorist_at(enemy));
    assert!(sees_clear_threat(&team.members, &sim, HUMAN, false));
    team.members[0].seen = vec![0];
    let slots = [HUMAN, mate];
    // One man sees a threat: he does not call, and the team waits for him
    let mut said = Vec::new();
    assert!(!team.elite_clear_calls(&sim, 1, &slots, &mut said, 0.0), "went on with a man who sees a threat");
    assert!(!said.contains(&HUMAN));
    // The classic limit passed: it goes on, and the room is not called again
    assert!(team.elite_clear_calls(&sim, 1, &slots, &mut said, CLEAR_LIMIT + 0.5));
    assert!(team.team.elite_reported_rooms.contains(&1));
    // With no threat every man calls once, and then the team goes on
    sim.npcs.clear();
    team.members[0].seen.clear();
    let mut said = Vec::new();
    let before = team.team.room_calls.len();
    assert!(team.elite_clear_calls(&sim, 2, &slots, &mut said, 0.0));
    assert_eq!(team.team.room_calls.len() - before, 2);
    assert!(team.elite_clear_calls(&sim, 2, &slots, &mut said, 0.0));
    assert_eq!(team.team.room_calls.len() - before, 2, "a man called twice");
    // The room is cleared for the team only once the call is made
    assert_eq!(team.team.pending_cleared, vec![1, 2]);
}

// Fix round: a man's call is his own; one partial clear is not every man's call
#[test]
fn rv_a_partial_clear_does_not_stand_for_the_whole_rooms_calls() {
    let (mut sim, mut squad) = clear_course();
    squad.set_ai(crate::sim::squad::RainbowAi::Elite, 7);
    let mate = squad.members[0].slot;
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    let team = &mut squad.others[0];
    let at = sim.players[HUMAN].player.pos;
    let enemy = [at[0] + 100.0, at[1], at[2]];
    team.members[0].gunner.face_now(yaw_of(sub(enemy, at)), 0.0);
    sim.npcs.push(terrorist_at(enemy));
    team.members[0].seen = vec![0];
    let slots = [HUMAN, mate];
    let mut said = Vec::new();
    assert!(!team.elite_clear_calls(&sim, 1, &slots, &mut said, 0.0));
    assert_eq!(said, vec![mate], "the one who sees no one calls");
    let calls = team.team.room_calls.len();
    // The entry is interrupted and made again: its own record is fresh, but the room was only
    // partly called
    let mut again = Vec::new();
    assert!(!team.elite_clear_calls(&sim, 1, &slots, &mut again, 0.0), "the room was only partly called");
    assert_eq!(team.team.room_calls.len(), calls, "the man who called does not call twice");
}

// Fix round: an entrant who sees a threat by the elite's own sight does not call clear
#[test]
fn rv_a_man_who_sees_a_threat_by_elite_sight_does_not_call_clear() {
    let (mut sim, mut squad) = clear_course();
    squad.set_ai(crate::sim::squad::RainbowAi::Elite, 7);
    let mate = squad.members[0].slot;
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    let team = &mut squad.others[0];
    // Nothing the classic scan finds, but he has a terrorist in his elite sight
    team.members[0].seen = vec![0];
    let mut said = Vec::new();
    assert!(!team.elite_clear_calls(&sim, 1, &[HUMAN, mate], &mut said, 0.0));
    assert!(!said.contains(&HUMAN));
}

// Fix round: while the entry holds the team for the clear calls, the plan's waypoint neither
// gives up nor counts as reached
#[test]
fn rv_the_plan_waits_while_the_entry_holds_for_the_clear_calls() {
    let (mut sim, mut squad) = clear_course();
    squad.set_ai(crate::sim::squad::RainbowAi::Elite, 7);
    let input = stand(&sim);
    squad.tick(&mut sim, HUMAN, input);
    let up = squad.up(&sim);
    let goal = [400.0, 0.0, 400.0];
    let started = |sim: &Sim| {
        let mut r = Running::new(Queued { step: mv(400.0, 400.0), order: false, search: false }, sim.time);
        r.best = 0.0;
        r.best_at = sim.time - 100.0;
        r
    };
    let mut r = started(&sim);
    assert!(matches!(squad.go_to(&sim, &up, &mut r, goal, 30.0), Leg::Failed), "a leg that made no headway fails");
    squad.set_clear_wait(true);
    assert!(squad.entry_clear_wait());
    let mut r = started(&sim);
    assert!(matches!(squad.go_to(&sim, &up, &mut r, goal, 30.0), Leg::Moving), "the plan waits for the clear calls");
    assert_eq!(r.best_at, sim.time, "and its clock stands");
}

#[test]
fn room_radio_visible_enemy_blocks_a_clear_call() {
    let (mut sim, mut squad) = clear_course();
    squad.set_plan(0, &[Step::ClearRoom { at: [-300.0, 0.0, 0.0] }], true);
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    assert!(clear_calls(&mut sim, &mut squad, HUMAN, TICK).is_empty());
    let team = &mut squad.others[0];
    let spot = team.team.cur.as_ref().unwrap().spots[0];
    sim.players[HUMAN].player.pos = spot.at;
    let enemy = [100.0, 0.0, 0.0];
    team.members[0].gunner.face_now(yaw_of(sub(enemy, spot.at)), 0.0);
    sim.npcs.push(terrorist_at(enemy));
    assert!(sees_clear_threat(&team.members, &sim, HUMAN, false));
    assert!(!clear_calls(&mut sim, &mut squad, HUMAN, TICK).contains(&HUMAN));
    sim.npcs.clear();
    assert!(clear_calls(&mut sim, &mut squad, HUMAN, 10.0).contains(&HUMAN), "{:?}", told(&squad));
}

// Members of a Snipe move in list order: one gets his spot and moves only once every earlier
// member in the list is at his spot and placed (within r + 5 on the flat)
#[test]
fn snipe_members_move_one_by_one_in_list_order() {
    let step = Step::Snipe { at: [-200.0, 0.0, 100.0], target: [300.0, 0.0, 100.0], code: 1 };
    let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -200.0), &[step]);
    let mut saw_k1_alone = false;
    let mut k2_never_early = true;
    for _ in 0..(15.0 / TICK).round() as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let t = &squad.others[0];
        if let Some(sn) = t.team.snipe() {
            assert_eq!(sn.entries.len(), 3);
            let k1 = &sn.entries[1];
            let k2 = &sn.entries[2];
            if k1.assigned && !k1.placed {
                saw_k1_alone = true;
                if k2.assigned {
                    k2_never_early = false;
                }
            }
        }
    }
    assert!(saw_k1_alone, "second listed member never had a moving window before placement");
    assert!(k2_never_early, "third listed member moved before the second was placed within r + 5");
    let sn = squad.others[0].team.snipe().expect("still at the Snipe post");
    assert!(sn.entries.iter().all(|e| e.assigned && e.placed), "all members should be placed: {sn:?}");

    // When the first listed shooter is not the leader (higher Sniper skill on member 1), the leader
    // is listed second and must wait at the post until the first listed member is placed
    let step = Step::Snipe { at: [-200.0, 0.0, 100.0], target: [300.0, 0.0, 100.0], code: 1 };
    let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -200.0), &[step]);
    let leader_slot = squad.others[0].members[0].slot;
    let sniper_slot = squad.others[0].members[1].slot;
    squad.others[0].stats.push((sniper_slot, crate::sim::brain::skill::Stats { sniper: 95.0, ..Default::default() }));
    squad.others[0].stats.push((leader_slot, crate::sim::brain::skill::Stats { sniper: 20.0, ..Default::default() }));
    let mut saw_sniper_first = false;
    for _ in 0..(15.0 / TICK).round() as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if let Some(sn) = squad.others[0].team.snipe() {
            assert_eq!(sn.entries[0].slot, sniper_slot);
            assert_eq!(sn.entries[1].slot, leader_slot);
            if sn.entries[0].assigned && !sn.entries[0].placed {
                saw_sniper_first = true;
                assert!(!sn.entries[1].assigned, "leader moved before first listed shooter was placed");
            }
        }
    }
    assert!(saw_sniper_first, "non-leader shooter never had a moving window before placement");
    let sn = squad.others[0].team.snipe().expect("still at the Snipe post");
    assert!(sn.entries.iter().all(|e| e.assigned && e.placed), "all placed: {sn:?}");
}

// A Snipe shooter's "sees the area" check casts from 75 above his feet to 150 above the aim:
// clear, or a hit within 200 of the aim, means he sees the area; blocked further out means not
#[test]
fn snipe_sees_area_checks_ray_from_75_up_to_aim_150_up() {
    let (sim, _) = room(0);
    let shooter = [0.0, 0.0, -300.0];
    let aim = [0.0, 0.0, 300.0];
    assert!(snipe_sees_area(&sim, shooter, aim), "clear line sees the area");

    // Wall across the middle of the room: 300 away from the aim -> blocked
    let (mut blocked, _) = room(0);
    blocked.world.add_wall(0.0, 300.0, 400.0);
    assert!(!snipe_sees_area(&blocked, shooter, aim), "wall 300 short of aim blocks sight of the area");

    // Wall right near the aim: hit at z = 250, y ~ 143 -> dist3([0, 143, 250], [0, 0, 300]) ~ 151 <= 200 -> sees
    let (mut near_aim, _) = room(0);
    near_aim.world.add_wall(250.0, 300.0, 400.0);
    assert!(snipe_sees_area(&near_aim, shooter, aim), "hit within 200 of aim still sees the area");

    // Low wall below the ray (ray at z = 0 is at y = 112.5, wall height 80) -> clear
    let (mut low_wall, _) = room(0);
    low_wall.world.add_wall(0.0, 80.0, 400.0);
    assert!(snipe_sees_area(&low_wall, shooter, aim), "low wall under the 75->150 ray does not block");

    // Live Snipe step records done and sees_area on the placed shooter
    let step = Step::Snipe { at: [0.0, 0.0, -250.0], target: [0.0, 0.0, 300.0], code: 1 };
    let (mut sim, mut squad) = two_teams(0, 2, (0.0, -300.0), &[step]);
    sim.world.add_wall(0.0, 300.0, 400.0);
    go(&mut sim, &mut squad, 8.0);
    let sn = squad.others[0].team.snipe().expect("at Snipe post");
    let sh = sn.entries.iter().find(|e| e.shooter).expect("shooter");
    assert!(sh.done && !sh.sees_area, "blocked shooter should record done=true, sees_area=false: {sh:?}");
}

// A placed Snipe shooter with no target turns to the aim (phase -1), then steps phases 0..9 every
// 1 to 3 s, wrapping back to 0: even phases and 9 look at the aim, 1/5 to one side, 3/7 to the
// other, 1/3 up and 5/7 down, by 0.1 D unzoomed or 0.5 D across and 0.25 D up/down zoomed
#[test]
fn snipe_shooter_scans_ten_phases_with_no_target() {
    let eye = [0.0, 150.0, 0.0];
    let aim = [0.0, 150.0, 500.0]; // D = 500 along +z -> right = (-1, 0, 0)
    let near = |a: V3, b: V3| dist3(a, b) < 1e-2;
    for p in [-1, 0, 2, 4, 6, 8, 9] {
        assert!(near(snipe_scan_point(eye, aim, p, false), aim), "phase {p} unzoomed");
        assert!(near(snipe_scan_point(eye, aim, p, true), aim), "phase {p} zoomed");
    }
    // Unzoomed: 0.1 D = 50 across, 50 up/down
    assert!(near(snipe_scan_point(eye, aim, 1, false), [-50.0, 200.0, 500.0]));
    assert!(near(snipe_scan_point(eye, aim, 3, false), [50.0, 200.0, 500.0]));
    assert!(near(snipe_scan_point(eye, aim, 5, false), [-50.0, 100.0, 500.0]));
    assert!(near(snipe_scan_point(eye, aim, 7, false), [50.0, 100.0, 500.0]));
    // Zoomed: 0.5 D = 250 across, 0.25 D = 125 up/down
    assert!(near(snipe_scan_point(eye, aim, 1, true), [-250.0, 275.0, 500.0]));
    assert!(near(snipe_scan_point(eye, aim, 3, true), [250.0, 275.0, 500.0]));
    assert!(near(snipe_scan_point(eye, aim, 5, true), [-250.0, 25.0, 500.0]));
    assert!(near(snipe_scan_point(eye, aim, 7, true), [250.0, 25.0, 500.0]));
    // Raised flag: 0..=8 unless zoomed in phase 4; false in -1 and 9
    assert!(!snipe_scan_raised(-1, false));
    assert!(!snipe_scan_raised(9, false));
    for p in 0..=8 {
        assert!(snipe_scan_raised(p, false), "unzoomed phase {p}");
        assert_eq!(snipe_scan_raised(p, true), p != 4, "zoomed phase {p}");
    }

    // Live stepping: shooter cycles 0..=9 and wraps to 0 with 1..=3 s intervals, pitching up/down
    let step = Step::Snipe { at: [-200.0, 0.0, 100.0], target: [300.0, 0.0, 100.0], code: 1 };
    let (mut sim, mut squad) = two_teams(0, 2, (-250.0, 100.0), &[step]);
    let mut transitions: Vec<(i8, f32, bool)> = Vec::new();
    let mut up_pitch = false;
    let mut down_pitch = false;
    let mut last_phase: Option<i8> = None;
    for _ in 0..(35.0 / TICK).round() as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let t = &squad.others[0];
        if let Some(sn) = t.team.snipe() {
            let sh = sn.entries.iter().find(|e| e.shooter).expect("shooter");
            if last_phase != Some(sh.scan_phase) {
                transitions.push((sh.scan_phase, sim.time, sh.raised));
                last_phase = Some(sh.scan_phase);
            }
            let pitch = Input { pitch: sim.players[sh.slot].look.1, ..Input::default() }.look().1;
            let base_pitch = crate::net::bot::pitch_of(sub(sn.aim, sim.eye(sh.slot)));
            if matches!(sh.scan_phase, 1 | 3) && pitch > base_pitch + 2.0 {
                up_pitch = true;
            }
            if matches!(sh.scan_phase, 5 | 7) && pitch < base_pitch - 2.0 {
                down_pitch = true;
            }
        }
    }
    let phases: Vec<i8> = transitions.iter().map(|t| t.0).collect();
    assert!(phases.contains(&0) && phases.contains(&9), "never stepped full 0..9 cycle: {phases:?}");
    // Verify wrap 9 -> 0 and 1..3 s intervals between consecutive scan phases
    let mut wrapped = false;
    for w in transitions.windows(2) {
        let ((p0, t0, _), (p1, t1, _)) = (w[0], w[1]);
        if p0 >= 0 {
            assert_eq!(p1, (p0 + 1) % 10, "phases must advance in order: {phases:?}");
            let dt = t1 - t0;
            assert!((1.0 - TICK..=3.0 + TICK).contains(&dt), "scan step interval {dt} out of 1..3 s");
            if p0 == 9 && p1 == 0 {
                wrapped = true;
            }
        }
    }
    assert!(wrapped, "scan never wrapped from phase 9 back to 0: {phases:?}");
    assert!(transitions.iter().any(|&(p, _, r)| p == 9 && !r), "phase 9 must lower");
    assert!(transitions.iter().filter(|&&(p, _, _)| (0..=8).contains(&p)).all(|&(_, _, r)| r), "phases 0..=8 must stay raised");
    assert!(up_pitch && down_pitch, "shooter must pitch up in phases 1/3 and down in 5/7: up={up_pitch}, down={down_pitch}");
}

// A placed Snipe guard turns away from the aim (along POST - AIM) and then glances round every
// 4 to 18 s while keeping his facing away from the aim
#[test]
fn snipe_guard_looks_around_after_turning_away_from_aim() {
    let step = Step::Snipe { at: [-200.0, 0.0, 100.0], target: [300.0, 0.0, 100.0], code: 1 };
    let (mut sim, mut squad) = two_teams(0, 3, (-250.0, 100.0), &[step]);
    let mut glance_times: Vec<(usize, f32, &'static str)> = Vec::new();
    let mut last_seen: std::collections::HashMap<usize, u32> = std::collections::HashMap::new();
    for _ in 0..(45.0 / TICK).round() as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        let t = &squad.others[0];
        if let Some(sn) = t.team.snipe() {
            for e in sn.entries.iter().filter(|e| !e.shooter && e.assigned && e.placed) {
                assert!(e.face[0] < e.at[0], "guard facing must stay away from aim: {e:?}");
                if !e.guard_turned {
                    assert_eq!(e.glances, 0, "guard must not glance before turning away from aim");
                }
                let prev = last_seen.get(&e.slot).copied().unwrap_or(0);
                if e.glances > prev {
                    let m = t.members.iter().find(|m| m.slot == e.slot).expect("member");
                    let motion = m.glance.expect("glance recorded on member").0;
                    glance_times.push((e.slot, sim.time, motion));
                    last_seen.insert(e.slot, e.glances);
                }
            }
        }
    }
    let sn = squad.others[0].team.snipe().expect("at Snipe post");
    let guard_slot = sn.entries.iter().find(|e| !e.shooter).expect("guard").slot;
    let times: Vec<f32> = glance_times.iter().filter(|g| g.0 == guard_slot).map(|g| g.1).collect();
    assert!(times.len() >= 2, "guard should glance repeatedly over 45 s: {times:?}");
    assert!(glance_times.iter().all(|g| g.2 == "tmib_1"), "standing guard glances with tmib_1: {glance_times:?}");
    for w in times.windows(2) {
        let dt = w[1] - w[0];
        assert!((4.0 - TICK..=18.0 + TICK).contains(&dt), "guard look-around interval {dt} out of 4..18 s");
    }
}

// AI-led team, player-led team running its plan, and observer watching the team all run the same
// Snipe placement, area check, shooter scan and guard look-around
#[test]
fn snipe_behaves_the_same_for_ai_led_player_led_and_observer() {
    let step = Step::Snipe { at: [-200.0, 0.0, 100.0], target: [300.0, 0.0, 100.0], code: 1 };

    let check = |t: &Squad, label: &str| {
        let sn = t.team.snipe().unwrap_or_else(|| panic!("{label}: missing Snipe state"));
        assert!(sn.entries.iter().all(|e| e.assigned && e.placed), "{label}: not all placed: {sn:?}");
        let sh = sn.entries.iter().find(|e| e.shooter).expect("shooter");
        assert!(sh.done && sh.sees_area, "{label}: shooter did not see area: {sh:?}");
        assert!(sh.scan_phase >= 0, "{label}: shooter did not enter scan: {sh:?}");
        let gd = sn.entries.iter().find(|e| !e.shooter).expect("guard");
        assert!(gd.guard_turned && gd.glances >= 1, "{label}: guard did not turn and glance: {gd:?}");
    };

    // 1. AI-led team
    let (mut sim, mut squad) = two_teams(0, 3, (-250.0, 100.0), std::slice::from_ref(&step));
    go(&mut sim, &mut squad, 20.0);
    check(&squad.others[0], "ai-led");

    // 2. Player-led team released to run its plan
    let (mut sim, mut squad) = room(3);
    for (k, m) in squad.members.iter().enumerate() {
        sim.players[m.slot].player.pos = [-250.0 + 50.0 * k as f32, 0.0, 100.0];
    }
    squad.set_plan(0, std::slice::from_ref(&step), false);
    go(&mut sim, &mut squad, 20.0);
    check(&squad, "player-led");

    // 3. Observer mode watching the player's former team
    let (mut sim, mut squad) = room(2);
    sim.players[HUMAN].player.pos = [-250.0, 0.0, 100.0];
    for (k, m) in squad.members.iter().enumerate() {
        sim.players[m.slot].player.pos = [-200.0 + 50.0 * k as f32, 0.0, 100.0];
    }
    squad.set_plan(0, std::slice::from_ref(&step), true);
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    go(&mut sim, &mut squad, 20.0);
    check(&squad.others[0], "observer");
}

#[test]
fn ai_team_gets_through_locked_door_and_matches_when_observed() {
    let run_case = |observe: bool| {
        let steps = [Step::ManipulateObject { name: "locked_door".into() }, mv(0.0, 250.0)];
        let (mut sim, mut squad) = if observe {
            let (mut sim, mut squad) = room(2);
            sim.players[HUMAN].player.pos = [0.0, 0.0, -200.0];
            sim.players[squad.members[0].slot].player.pos = [0.0, 0.0, -260.0];
            (sim, squad)
        } else {
            two_teams(0, 2, (0.0, -200.0), &steps)
        };
        sim.locked_doors = true;
        sim.door_sounds = true;
        add_door(&mut sim, [0.0, 0.0, 0.0]);
        sim.doors[0].name = "locked_door".into();
        sim.gadgets.locked.push(0);
        for p in &mut sim.players {
            p.electronics = 100.0;
        }
        if observe {
            squad.set_plan(0, &steps, true);
            assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        }
        go(&mut sim, &mut squad, 12.0);
        assert!(!sim.gadgets.locked.contains(&0), "observe={observe}: locked door was not unlocked");
        assert!(sim.door_states[0].open >= 0.9, "observe={observe}: locked door did not open");
        let leader_slot = squad.others[0].members[0].slot;
        assert!(sim.players[leader_slot].player.pos[2] > 150.0, "observe={observe}: AI team did not walk through door: {:?}", sim.players[leader_slot].player.pos);
    };
    run_case(false);
    run_case(true);
}

#[test]
fn ai_team_manipulates_mission_object_and_matches_when_observed() {
    let run_case = |observe: bool| {
        let steps = [Step::ManipulateObject { name: "Keyboard".into() }, mv(0.0, 200.0)];
        let (mut sim, mut squad) = if observe {
            let (mut sim, mut squad) = room(2);
            sim.players[HUMAN].player.pos = [0.0, 0.0, -200.0];
            sim.players[squad.members[0].slot].player.pos = [0.0, 0.0, -260.0];
            (sim, squad)
        } else {
            two_teams(0, 2, (0.0, -200.0), &steps)
        };
        sim.mission_objects = true;
        for p in &mut sim.players {
            p.electronics = 100.0;
        }
        sim.gadgets.objects.push(crate::gadget::MissionObject {
            action: "Download Files".into(),
            name: "Keyboard".into(),
            model: "keyboard.mso".into(),
            pos: [0.0, 100.0, 0.0],
            turn: [0.0, 0.0, 0.0, 1.0],
            linked: vec![],
            done: false,
            minimum: Some(4.0),
            skill: Some(crate::mission::MsoSkill::Electronics),
            active: true,
            done_sound: None, destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None });
        if observe {
            squad.set_plan(0, &steps, true);
            assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        }
        let mut said = Vec::new();
        for _ in 0..(14.0 / TICK).round() as usize {
            squad.tick(&mut sim, HUMAN, Input::default());
            said.extend(squad.take_said().into_iter().map(|s| s.line));
        }
        assert!(sim.gadgets.objects[0].done, "observe={observe}: Keyboard not completed");
        let leader = squad.others[0].members[0].slot;
        assert!(sim.players[leader].player.pos[2] > 100.0, "observe={observe}: team did not move on after Keyboard: {:?}", sim.players[leader].player.pos);
        assert!(said.contains(&crate::voice::Line::Kind(crate::voice::kind_of("cmpac").unwrap())), "observe={observe}: missing start bark");
        assert!(said.contains(&crate::voice::Line::Kind(crate::voice::kind_of("cmpdn").unwrap())), "observe={observe}: missing finish bark");
    };
    run_case(false);
    run_case(true);
}

#[test]
fn ai_snipe_shooter_raises_scope_and_shoulders_gun_and_matches_when_observed() {
    let (psg, aws, m4) = (
        Path::new("data/kit/pw_psg1.wpn"),
        Path::new("data/kit/pw_aws.wpn"),
        Path::new("data/kit/pw_m4.wpn"),
    );
    if !psg.exists() || !aws.exists() || !m4.exists() {
        return;
    }
    let gun = |p: &Path| std::rc::Rc::new(crate::weapon::read(p).unwrap());
    let step = Step::Snipe { at: [-200.0, 0.0, 100.0], target: [300.0, 0.0, 100.0], code: 1 };
    for (weapon_path, want_zoom, observe) in [(psg, 6.0f32, false), (psg, 6.0, true), (aws, 3.0, false), (m4, 1.25, false)] {
        let (mut sim, mut squad) = if observe {
            let (mut sim, mut squad) = room(2);
            sim.players[HUMAN].player.pos = [-250.0, 0.0, 100.0];
            sim.players[squad.members[0].slot].player.pos = [-290.0, 0.0, 100.0];
            squad.set_plan(0, std::slice::from_ref(&step), true);
            assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
            (sim, squad)
        } else {
            two_teams(0, 2, (-250.0, 100.0), std::slice::from_ref(&step))
        };
        sim.weapon_zooms = true;
        sim.original_brain = true;
        let shooter = if observe { HUMAN } else { squad.others[0].members[0].slot };
        let partner = squad.others[0].members[1].slot;
        sim.arm(shooter, &[(gun(weapon_path), 2)]);
        sim.arm(partner, &[(gun(m4), 2)]);
        // Give low Assault (40) and high Sniper (100) so PSG1 zoom blends Sniper skill into spread_base: 1 at Sniper 100, 4 at Assault 40
        squad.others[0].stats.push((shooter, crate::sim::brain::skill::Stats { assault: 40.0, sniper: 100.0, ..crate::sim::brain::skill::Stats::default() }));
        let mut peaked = 1.0f32;
        let mut shouldered = false;
        let mut saw_blend = false;
        for _ in 0..(8.0 / TICK).round() as usize {
            squad.tick(&mut sim, HUMAN, Input::default());
            let mag = sim.magnification(shooter);
            peaked = peaked.max(mag);
            shouldered |= sim.zoom_shouldered(shooter);
            if want_zoom >= 6.0 && (mag - 6.0).abs() < 0.05 && sim.players[shooter].spread_base.is_some_and(|b| (b - 1.0).abs() < 0.01) {
                saw_blend = true;
            }
        }
        assert!((peaked - want_zoom).abs() < 0.05, "weapon={weapon_path:?} observe={observe}: peaked={peaked} want={want_zoom}");
        assert!(shouldered, "weapon={weapon_path:?} observe={observe}: rifle not shouldered while zoomed");
        if want_zoom >= 6.0 {
            assert!(saw_blend, "observe={observe}: zoomed PSG1 must blend Sniper skill into spread_base");
        }
    }
}

// The original's men with sniper rifles, when there are several or the leader has none, change between rifle and
// sidearm and between crouch and stand for as long as they are at a Snipe post
#[test]
fn snipers_at_a_snipe_post_settle_with_the_rifle_in_hand() {
    let kit = |file: &str| Some(std::rc::Rc::new(crate::weapon::read(Path::new(&format!("data/kit/{file}"))).ok()?));
    let (Some(psg), Some(m4), Some(pistol)) = (kit("pw_psg1.wpn"), kit("pw_m4.wpn"), kit("sw_45sd.wpn")) else { return };
    for rifles in [vec![0], vec![1], vec![2], vec![0, 1], vec![1, 2], vec![0, 1, 2], vec![0, 1, 2, 3]] {
        let (mut sim, mut squad) = two_teams(0, 4, (-250.0, 100.0), &[Step::Snipe { at: [-100.0, 0.0, 100.0], target: [300.0, 0.0, 100.0], code: 1 }]);
        (sim.weapon_zooms, sim.original_brain, sim.plan_execution, sim.operative_sight) = (true, true, true, true);
        let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
        for (k, &slot) in slots.iter().enumerate() {
            sim.arm(slot, &[(if rifles.contains(&k) { psg.clone() } else { m4.clone() }, 4), (pistol.clone(), 4)]);
        }
        go(&mut sim, &mut squad, 25.0);
        let state = |sim: &Sim| slots.iter().map(|&s| (sim.players[s].arms.current, sim.players[s].player.crouched)).collect::<Vec<_>>();
        let (mut last, mut changes) = (state(&sim), [0; 4]);
        for _ in 0..(20.0 / TICK) as usize {
            go(&mut sim, &mut squad, TICK);
            let now = state(&sim);
            for k in 0..4 {
                changes[k] += (now[k] != last[k]) as u32;
            }
            last = now;
        }
        assert!(changes.iter().all(|&n| n <= 2), "rifles {rifles:?}: changes {changes:?}, now {last:?}");
        assert!(rifles.iter().any(|&k| last[k].0 == 0), "rifles {rifles:?}: one of them shoots: {last:?}");
    }
}

#[test]
fn rm13_blue_snipe_zooms_psg1_and_shoulders_gun() {
    let (Some((mut sim, _)), Ok(plan)) = (level("rm13"), crate::plan::read(Path::new("data/plan/rm13_mis.pln"))) else { return };
    let psg_path = Path::new("data/kit/pw_psg1.wpn");
    if !psg_path.exists() {
        return;
    }
    sim.weapon_zooms = true;
    sim.original_brain = true;
    sim.npcs.retain(|n| n.mind.is_none());
    let start = plan.start(crate::plan::StartRule::live(7)).unwrap();
    let own = start.teams.iter().find(|t| t.number == 0).unwrap();
    let snipe_post = own.orders.iter().find_map(|s| match *s { Step::Snipe { at, .. } => Some(at), _ => None }).unwrap();
    let blue_start = [own.at[0], sim.world.ground_at(own.at[0], own.at[2], own.at[1] + 100.0).unwrap_or(own.at[1]), own.at[2]];
    let partner_at = [blue_start[0] - 60.0, sim.world.ground_at(blue_start[0] - 60.0, blue_start[2], blue_start[1] + 100.0).unwrap_or(blue_start[1]), blue_start[2]];
    sim.players[HUMAN].player = Player::new(blue_start);
    let mut squad = Squad::new(Some(Navigation::for_squad_from(&sim, "data/map/rm13/rm13.map", &[blue_start])));
    let mates = squad.enlist_at(&mut sim, HUMAN, &[partner_at], 1);
    let psg = std::rc::Rc::new(crate::weapon::read(psg_path).unwrap());
    sim.arm(HUMAN, &[(psg, 2)]);
    squad.set_plan(0, &own.orders, true);
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    let mut zoomed_at_post = false;
    let mut shouldered_at_post = false;
    for _ in 0..(25.0 / TICK).round() as usize {
        squad.tick(&mut sim, HUMAN, Input::default());
        if squad.viewed(HUMAN).team.snipe().is_some() && (sim.magnification(HUMAN) - 6.0).abs() < 0.1 {
            zoomed_at_post = true;
            shouldered_at_post |= sim.zoom_shouldered(HUMAN);
            break;
        }
    }
    let leader_pos = sim.players[HUMAN].player.pos;
    let partner_pos = sim.players[mates[0]].player.pos;
    let short_of_post = flat(leader_pos, snipe_post);
    let partner_sep = flat(leader_pos, partner_pos);
    eprintln!("RM13 blue Snipe: leader short_of_post={short_of_post:.1}, partner_sep={partner_sep:.1}, mag={:.2}, shouldered={shouldered_at_post}", sim.magnification(HUMAN));
    assert!(zoomed_at_post, "RM13 blue slot 0 with PSG1 did not zoom to 6x at Snipe post (short={short_of_post:.1}, snipe={:?})", squad.viewed(HUMAN).team.snipe().is_some());
    assert!(shouldered_at_post, "RM13 blue slot 0 rifle not shouldered at Snipe post");
}

#[test]
fn a_sniper_at_a_cl08_post_shoots_a_terrorist_75_m_off_under_either_ai() {
    let Ok(psg) = crate::weapon::read(Path::new("data/kit/pw_psg1.wpn")) else { return };
    let psg = std::rc::Rc::new(psg);
    for ai in [RainbowAi::Original, RainbowAi::Elite] {
        let Some((mut sim, _)) = level("cl08") else { return };
        (sim.weapon_zooms, sim.original_brain, sim.operative_sight, sim.aim_at_seen_part) = (true, true, true, true);
        let floor = |sim: &Sim, at: V3| [at[0], sim.world.ground_at(at[0], at[2], at[1] + 100.0).unwrap_or(at[1]), at[2]];
        let post = floor(&sim, [41050.0, 32767.0, 39644.0]);
        let enemy_at = floor(&sim, [48527.0, 32767.0, 39255.0]);
        sim.npcs.clear();
        sim.npcs.push(terrorist_at(enemy_at));
        sim.players[HUMAN].player = Player::new([post[0] - 400.0, post[1], post[2]]);
        let start = [post[0] - 60.0, post[1], post[2]];
        let mut squad = Squad::new(Some(Navigation::for_squad_from(&sim, "data/map/cl08/cl08.map", &[start])));
        let mut green = squad.sibling();
        let man = green.raise_team(&mut sim, &[start], 0.0)[0];
        green.set_plan(2, &[Step::Snipe { at: post, target: [47337.5, 32767.0, 38455.4], code: 1 }], false);
        squad.add_team(green);
        squad.set_ai(ai, 1);
        squad.snipers_hold = Some(false);
        sim.arm(man, &[(psg.clone(), 5)]);
        let mut shot_at = None;
        for k in 0..(60.0 / TICK) as usize {
            squad.tick(&mut sim, HUMAN, Input::default());
            if sim.npcs[0].health.is_dead() || sim.npcs[0].health.hp < 100.0 {
                shot_at = Some(k as f32 * TICK);
                break;
            }
        }
        assert!(shot_at.is_some(), "{ai:?}: 60 s at the post and no hit");
    }
}

#[test]
fn rm10_red_snipe_one_man_turns_back_to_aim_after_kill_on_the_way_in() {
    let (Some((mut sim, _)), Ok(plan)) = (level("rm10"), crate::plan::read(Path::new("data/plan/rm10_mis.pln"))) else { return };
    let m4_path = Path::new("data/kit/pw_m4.wpn");
    if !m4_path.exists() {
        return;
    }
    sim.weapon_zooms = true;
    sim.original_brain = true;
    let start = plan.start(crate::plan::StartRule::live(7)).unwrap();
    let red = start.teams.iter().find(|t| t.number == 1).unwrap();
    let (aim, post) = red.orders.iter().find_map(|s| match *s { Step::Snipe { at, target, .. } => Some((target, at)), _ => None }).unwrap();
    let near_start = [33067.0, sim.world.ground_at(33067.0, 29667.0, 33327.0).unwrap_or(33227.0), 29667.0];
    let enemy_pos = [33067.0, sim.world.ground_at(33067.0, 29820.0, 33327.0).unwrap_or(33227.0), 29820.0];
    let human_start = [start.at[0], sim.world.ground_at(start.at[0], start.at[2], start.at[1] + 100.0).unwrap_or(start.at[1]), start.at[2]];
    sim.npcs.clear();
    let mut enemy = terrorist_at(enemy_pos);
    enemy.health.hp = 1.0;
    sim.npcs.push(enemy);
    sim.players[HUMAN].player = Player::new(human_start);
    let mut squad = Squad::new(Some(Navigation::for_squad_from(&sim, "data/map/rm10/rm10.map", &[near_start])));
    let red_steps = vec![
        Step::MoveTo { at: [33067.0, near_start[1], 29787.0], flag: 1 },
        Step::Snipe { at: post, target: aim, code: 1 },
    ];
    let mut red_team = squad.sibling();
    let slots = red_team.raise_team(&mut sim, &[near_start], 0.0);
    let man = slots[0];
    red_team.set_plan(1, &red_steps, false);
    squad.add_team(red_team);
    sim.arm(man, &[(std::rc::Rc::new(crate::weapon::read(m4_path).unwrap()), 3)]);
    let mut killed = false;
    let mut faced_aim = false;
    let mut zoomed = false;
    for _ in 0..(20.0 / TICK).round() as usize {
        squad.tick(&mut sim, HUMAN, Input::default());
        if sim.npcs[0].health.hp <= 0.0 {
            killed = true;
        }
        if killed && squad.others[0].team.snipe().is_some() {
            let eye = sim.eye(man);
            let want_yaw = yaw_of(sub(aim, eye));
            let got_yaw = dequantize(sim.players[man].look.0);
            if angle_between(got_yaw, want_yaw).abs() < 15.0 {
                faced_aim = true;
            }
            if sim.magnification(man) > 1.1 {
                zoomed = true;
            }
            if faced_aim && zoomed {
                break;
            }
        }
    }
    assert!(killed, "RM10 red man did not kill terrorist on the way in");
    assert!(faced_aim, "RM10 red man did not turn back to Snipe aim after kill");
    assert!(zoomed, "RM10 red man did not raise M4 1.25x zoom at Snipe post");
}

#[test]
fn ai_snipe_partner_falls_back_when_sht_walk_sweep_hits_a_ledge() {
    use crate::sht::{Area, Grid, Room, Sht, Wall};
    let step = Step::Snipe { at: [-200.0, 0.0, 100.0], target: [300.0, 0.0, 100.0], code: 1 };
    let (mut sim, mut squad) = two_teams(0, 2, (-220.0, 100.0), std::slice::from_ref(&step));
    // Build a single-room Sht covering the demo room (-500..500) with a low ledge (top = 60 <= STEP 61)
    // right between the post (-200, 100) and the guard's snipe spot behind/beside it
    let floor_tris = crate::sht::tests::square(-500.0, -500.0, 500.0, 500.0, 0.0).to_vec();
    // Ledge wall strips encircling the post 40 units away so any side/rear partner spot crosses a ledge
    let walls = vec![
        Wall { flags: 0, bottom: 0.0, top: 60.0, from: [-240.0, -400.0], to: [-240.0, 400.0], normal: [1.0, 0.0] },
        Wall { flags: 0, bottom: 0.0, top: 60.0, from: [-400.0, 60.0], to: [400.0, 60.0], normal: [0.0, 1.0] },
        Wall { flags: 0, bottom: 0.0, top: 60.0, from: [-400.0, 140.0], to: [400.0, 140.0], normal: [0.0, 1.0] },
    ];
    let grid = Grid { min: [-500.0, -500.0], max: [500.0, 500.0], cells: [1, 1], cover: vec![vec![]], walls: vec![vec![0, 1, 2]], floors: vec![] };
    let area = Area { name: "a".into(), bounds: [-500.0, -10.0, -500.0, 500.0, 300.0, 500.0], levels: vec![1.0], nodes: vec![], links: vec![], chains: vec![], floor_tris: vec![0, 1], cover: vec![], grid };
    sim.sht = Some(Sht { rooms: vec![Room { name: "1".into(), floor_tris, walls, areas: vec![area], floors: vec![], cells: [1; 3], bounds: [-500.0, -10.0, -500.0, 500.0, 300.0, 500.0] }], links: vec![] });
    let leader = squad.others[0].members[0].slot;
    for _ in 0..(4.0 / TICK).round() as usize {
        squad.tick(&mut sim, HUMAN, Input::default());
        if let Some(sn) = squad.others[0].team.snipe() {
            if sn.entries.len() >= 2 && sn.entries[1].assigned {
                let leader_pos = sim.players[leader].player.pos;
                let assigned_at = sn.entries[1].at;
                // Because the ledge blocked the sweep, the partner took the leader's position (not the blocked spot)
                let dist_to_leader = (assigned_at[0] - leader_pos[0]).hypot(assigned_at[2] - leader_pos[2]);
                assert!(dist_to_leader < 25.0, "expected partner fallback near leader {leader_pos:?}, got {assigned_at:?}");
                return;
            }
        }
    }
    panic!("AI snipe partner was never assigned a spot");
}

// A Snipe with no aim point (the planner's default aim, one unit ahead of the post at its own level)
// scans level along the way the post faces, never down at the ground
fn level_scan_faces(sim: &mut Sim, squad: &mut Squad, team: usize, seconds: f32) -> (usize, f32, f32) {
    let (mut seen, mut worst_dy, mut nearest) = (0, 0.0f32, f32::MAX);
    for _ in 0..(seconds / TICK).round() as usize {
        let input = stand(sim);
        squad.tick(sim, HUMAN, input);
        let t = if team == 0 { &*squad } else { &squad.others[team - 1] };
        let Some(sn) = t.team.snipe() else { continue };
        for e in sn.entries.iter().filter(|e| e.shooter && e.assigned && e.placed && e.done && matches!(e.scan_phase, -1 | 0 | 2 | 4 | 6 | 8 | 9)) {
            let eye = sim.eye(e.slot);
            seen += 1;
            worst_dy = worst_dy.max((e.face[1] - eye[1]).abs());
            nearest = nearest.min(flat(e.face, sn.post));
        }
    }
    (seen, worst_dy, nearest)
}

#[test]
fn a_snipe_with_no_aim_point_scans_level_and_not_down_at_the_ground() {
    let step = Step::Snipe { at: [-200.0, 0.0, 100.0], target: [-199.0, 0.0, 100.0], code: 1 };
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[step]);
    let (seen, worst_dy, nearest) = level_scan_faces(&mut sim, &mut squad, 1, 20.0);
    assert!(seen > 0, "the sniper never scanned");
    assert!(worst_dy < 1.0, "he looks {worst_dy} off his eye level");
    assert!(nearest > 500.0, "he looks at a point {nearest} from his post, not far along the way he faces");
}

#[test]
fn a_snipe_with_no_aim_point_raises_the_scope_on_a_terrorist_in_sight() {
    let step = Step::Snipe { at: [-200.0, 0.0, 100.0], target: [-199.0, 0.0, 100.0], code: 1 };
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[step]);
    go(&mut sim, &mut squad, 9.0);
    sim.npcs.push(terrorist_at([300.0, 0.0, 100.0]));
    let mut raised = false;
    for _ in 0..(6.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        raised |= squad.others[0].team.snipe().is_some_and(|sn| sn.entries.iter().any(|e| e.shooter && e.raised));
    }
    assert!(raised, "the scope never came up on the terrorist in sight");
}

#[test]
fn the_snipe_here_order_takes_a_post_with_no_direction_when_the_setting_is_on() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    squad.set_snipe_anywhere(false);
    assert_ne!(squad.command_aimed(&mut sim, HUMAN, Command::TeamSnipeHere, None, None), "Team: Snipe here");
    squad.set_snipe_anywhere(true);
    assert_eq!(squad.command_aimed(&mut sim, HUMAN, Command::TeamSnipeHere, None, None), "Team: Snipe here");
    go(&mut sim, &mut squad, 12.0);
    assert!(matches!(squad.team.current(), Some(Step::Snipe { .. })), "{:?}", told(&squad));
    let (seen, worst_dy, nearest) = level_scan_faces(&mut sim, &mut squad, 0, 10.0);
    assert!(seen > 0, "nobody scanned");
    assert!(worst_dy < 1.0 && nearest > 500.0, "dy {worst_dy}, nearest {nearest}");
}

// A man of the original's rules calls clear unless he has a terrorist of his own to fight: one who only stands where he could be
// seen, and whom he has not made out, does not keep him from it
#[test]
fn by_the_originals_rules_only_the_threat_he_has_keeps_a_man_from_calling_clear() {
    let (mut sim, mut squad) = two_teams(0, 1, (0.0, -300.0), &[mv(0.0, -300.0)]);
    sim.original_brain = true;
    sim.npcs.push(terrorist_at([0.0, 0.0, 100.0]));
    let slot = squad.others[0].members[0].slot;
    sim.players[slot].player.pos = [0.0, 0.0, -300.0];
    let team = &mut squad.others[0];
    team.members[0].gunner.face_now(yaw_of([0.0, 0.0, 1.0]), 0.0);
    assert!(sees_clear_threat(&team.members, &sim, slot, false), "he stands in plain sight");
    team.members[0].target = None;
    assert!(!sees_clear_threat(&team.members, &sim, slot, true));
    team.members[0].target = Some(crate::sim::squad::Held { npc: 0, aim: [0.0, 100.0, 100.0], seen_at: sim.time });
    assert!(sees_clear_threat(&team.members, &sim, slot, true));
}

#[test]
fn clear_entry_ends_when_a_member_never_calls_clear() {
    let (mut sim, mut squad) = clear_course();
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    // Walk into room 2 until the automatic room-entry clear starts
    let mut started = false;
    for _ in 0..(10.0 / TICK).round() as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if squad.others[0].team.cur.as_ref().and_then(|r| r.entry_clear.as_ref()).is_some() {
            started = true;
            break;
        }
    }
    assert!(started, "team never started clear_entry in room 2: {:?}", told(&squad));
    // Place an invincible terrorist in sight of the clearing members so clear_said stays empty
    let mut t = terrorist_at([150.0, 0.0, 0.0]);
    t.health.hp = 1.0e9;
    sim.npcs.push(t);
    // The clear's time passes: it ends, called or not
    for _ in 0..(4.0 / TICK).round() as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
    }
    assert!(sim.cleared_rooms.contains(&2), "clear_entry should be over after its time: {:?}", told(&squad));
    assert!(squad.others[0].team.cur.as_ref().and_then(|r| r.entry_clear.as_ref()).is_none(), "entry_clear should have ended");
}

#[test]
fn ai_work_object_and_lockpick_recover_when_was_use_is_already_down() {
    // 1. Mission object with was_use already true on arrival
    {
        let steps = [Step::ManipulateObject { name: "Keyboard".into() }];
        let (mut sim, mut squad) = two_teams(0, 2, (0.0, -50.0), &steps);
        sim.mission_objects = true;
        for p in &mut sim.players {
            p.electronics = 100.0;
        }
        sim.gadgets.objects.push(crate::gadget::MissionObject {
            action: "Download Files".into(),
            name: "Keyboard".into(),
            model: "keyboard.mso".into(),
            pos: [0.0, 100.0, 0.0],
            turn: [0.0, 0.0, 0.0, 1.0],
            linked: vec![],
            done: false,
            minimum: Some(1.0),
            skill: Some(crate::mission::MsoSkill::Electronics),
            active: true,
            done_sound: None, destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None });
        let leader = squad.others[0].members[0].slot;
        sim.players[leader].was_use = true;
        go(&mut sim, &mut squad, 6.0);
        assert!(sim.gadgets.objects[0].done, "AI should release and re-press use_key to start working mission object");
    }
    // 2. Locked door with was_use already true on arrival
    {
        let steps = [Step::ManipulateObject { name: "locked_door".into() }];
        let (mut sim, mut squad) = two_teams(0, 2, (0.0, -80.0), &steps);
        sim.locked_doors = true;
        sim.door_sounds = true;
        add_door(&mut sim, [0.0, 0.0, 0.0]);
        sim.doors[0].name = "locked_door".into();
        sim.gadgets.locked.push(0);
        for p in &mut sim.players {
            p.electronics = 100.0;
        }
        let leader = squad.others[0].members[0].slot;
        sim.players[leader].was_use = true;
        go(&mut sim, &mut squad, 8.0);
        assert!(!sim.gadgets.locked.contains(&0), "AI should release and re-press use_key to start picking locked door");
    }
}

/// A terrorist nobody kills, where the team's leader sees him, or out of everyone's way
fn threaten(sim: &mut Sim, on: bool) {
    if sim.npcs.is_empty() {
        let mut t = terrorist_at([0.0, 0.0, -50.0]);
        t.health.hp = 1.0e9;
        sim.npcs.push(t);
    }
    sim.npcs[0].pos = if on { [200.0, sim.npcs[0].pos[1], -50.0] } else { [1.0e6, sim.npcs[0].pos[1], 1.0e6] };
}

/// Ticks until `done` holds, giving the seconds it took
fn until(sim: &mut Sim, squad: &mut Squad, limit: f32, done: impl Fn(&Sim) -> bool) -> f32 {
    let mut n = 0;
    while !done(sim) {
        assert!((n as f32) * TICK < limit, "not within {limit} s: {:?}", told(squad));
        go(sim, squad, TICK);
        n += 1;
    }
    n as f32 * TICK
}

fn keyboard_course() -> (Sim, Squad, usize) {
    let (mut sim, squad) = two_teams(0, 1, (0.0, -50.0), &[Step::ManipulateObject { name: "Keyboard".into() }]);
    sim.mission_objects = true;
    for p in &mut sim.players {
        p.electronics = 100.0;
    }
    sim.gadgets.objects.push(crate::gadget::MissionObject {
        action: "Download Files".into(), name: "Keyboard".into(), model: "keyboard.mso".into(), pos: [0.0, 100.0, 0.0], turn: [0.0, 0.0, 0.0, 1.0],
        linked: vec![], done: false, minimum: Some(4.0), skill: Some(crate::mission::MsoSkill::Electronics), active: true, done_sound: None, destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None,
    });
    let leader = squad.others[0].members[0].slot;
    (sim, squad, leader)
}

fn lines(squad: &mut Squad, finish: bool) -> usize {
    let kind = crate::voice::Line::Kind(crate::voice::mission_action_kind("Download Files", finish).unwrap());
    squad.take_said().iter().filter(|s| s.line == kind).count()
}

/// What he works is shot to pieces: he leaves it, and the plan goes on
#[test]
fn a_man_leaves_an_object_that_is_destroyed_under_his_hands() {
    for ai in [crate::sim::squad::RainbowAi::Original, crate::sim::squad::RainbowAi::Elite] {
        let (mut sim, mut squad, leader) = keyboard_course();
        squad.others[0].set_ai(ai, 7);
        until(&mut sim, &mut squad, 8.0, |s| s.is_working(leader));
        sim.gadgets.objects[0].wear.gone = true;
        go(&mut sim, &mut squad, 1.0);
        assert!(!sim.is_working(leader) && !sim.gadgets.objects[0].done);
        assert!(squad.others[0].team.cur.is_none() && squad.others[0].team.queue.is_empty(), "{ai:?}: the step is over");
    }
}

#[test]
fn a_threat_stops_the_work_on_an_object_and_it_starts_anew() {
    for ai in [crate::sim::squad::RainbowAi::Original, crate::sim::squad::RainbowAi::Elite] {
        threat_stops_the_work_on_an_object_and_it_starts_anew(ai);
    }
}

fn threat_stops_the_work_on_an_object_and_it_starts_anew(ai: crate::sim::squad::RainbowAi) {
    let (mut sim, mut squad, leader) = keyboard_course();
    squad.others[0].set_ai(ai, 7);
    until(&mut sim, &mut squad, 8.0, |s| s.is_working(leader));
    go(&mut sim, &mut squad, 2.0);
    assert_eq!(lines(&mut squad, false), 1);
    threaten(&mut sim, true);
    go(&mut sim, &mut squad, 1.0);
    assert!(!sim.is_working(leader) && !sim.gadgets.objects[0].done, "he fights and works no longer");
    go(&mut sim, &mut squad, 5.0);
    assert!(!sim.gadgets.objects[0].done, "never through a fight");
    threaten(&mut sim, false);
    // 100 over his skill and the object's four seconds, all over again
    let took = until(&mut sim, &mut squad, 12.0, |s| s.gadgets.objects[0].done);
    assert!(took >= 5.0 - 0.1, "done after {took} s");
    assert_eq!(lines(&mut squad, false), 1, "the start line again");
    go(&mut sim, &mut squad, 0.5);
    assert_eq!(lines(&mut squad, true), 1, "the man who worked says it is done");
}

#[test]
fn the_done_line_is_not_said_by_a_man_who_was_not_working() {
    let (mut sim, mut squad, leader) = keyboard_course();
    until(&mut sim, &mut squad, 8.0, |s| s.is_working(leader));
    threaten(&mut sim, true);
    go(&mut sim, &mut squad, 1.0);
    squad.take_said();
    sim.gadgets.objects[0].done = true;
    go(&mut sim, &mut squad, 0.5);
    assert_eq!(lines(&mut squad, true), 0);
}

#[test]
fn the_done_line_is_not_said_when_another_man_finishes_the_work() {
    let (mut sim, mut squad, leader) = keyboard_course();
    until(&mut sim, &mut squad, 8.0, |s| s.is_working(leader));
    squad.take_said();
    let other = (0..sim.players.len()).find(|&s| s != leader).expect("a second man");
    sim.finish(other, crate::gadget::Target::Object(0), &mut Vec::new());
    go(&mut sim, &mut squad, 0.5);
    assert_eq!(lines(&mut squad, true), 0);
}

#[test]
fn a_man_who_takes_over_the_work_says_the_start_line_himself() {
    let (mut sim, mut squad) = two_teams(0, 2, (0.0, -50.0), &[Step::ManipulateObject { name: "Keyboard".into() }]);
    let (course, _, _) = keyboard_course();
    sim.mission_objects = true;
    for p in &mut sim.players {
        p.electronics = 100.0;
    }
    sim.gadgets.objects.push(course.gadgets.objects[0].clone());
    let leader = squad.others[0].members[0].slot;
    until(&mut sim, &mut squad, 8.0, |s| s.is_working(leader));
    squad.take_said();
    sim.players[leader].active = false;
    let next = squad.others[0].members[1].slot;
    until(&mut sim, &mut squad, 12.0, |s| s.is_working(next));
    assert_eq!(lines(&mut squad, false), 1);
}

#[test]
fn a_threat_stops_the_pick_of_a_lock_and_it_starts_anew() {
    for ai in [crate::sim::squad::RainbowAi::Original, crate::sim::squad::RainbowAi::Elite] {
        threat_stops_the_pick_of_a_lock_and_it_starts_anew(ai);
    }
}

fn threat_stops_the_pick_of_a_lock_and_it_starts_anew(ai: crate::sim::squad::RainbowAi) {
    let (mut sim, mut squad) = two_teams(0, 1, (0.0, -80.0), &[Step::ManipulateObject { name: "locked_door".into() }]);
    squad.others[0].set_ai(ai, 7);
    sim.locked_doors = true;
    add_door(&mut sim, [0.0, 0.0, 0.0]);
    sim.doors[0].name = "locked_door".into();
    sim.gadgets.locked.push(0);
    for p in &mut sim.players {
        p.electronics = 100.0;
    }
    let leader = squad.others[0].members[0].slot;
    until(&mut sim, &mut squad, 8.0, |s| s.is_picking(leader));
    let whole = sim.gadgets.hold_of(leader).unwrap().duration;
    go(&mut sim, &mut squad, whole / 2.0);
    threaten(&mut sim, true);
    go(&mut sim, &mut squad, 1.0);
    assert!(!sim.is_picking(leader));
    go(&mut sim, &mut squad, whole + 1.0);
    assert!(sim.gadgets.locked.contains(&0), "never through a fight");
    threaten(&mut sim, false);
    let took = until(&mut sim, &mut squad, whole + 6.0, |s| !s.gadgets.locked.contains(&0));
    assert!(took >= whole - 0.1, "open after {took} s of {whole}");
}

// A team of six (the team_size setting at 6) clearing a room: the five sectors go to the first
// five in file order, and the sixth, with none, follows the one ahead
#[test]
fn six_men_enter_a_room_and_the_sixth_follows_the_one_ahead() {
    let at = [0.0, 0.0, 200.0];
    let (mut sim, mut squad) = two_teams(0, 6, (-150.0, -250.0), &[Step::ClearRoom { at }]);
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    assert_eq!(slots.len(), 6);
    let mut p: Vec<V3> = Vec::new();
    for _ in 0..(16.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        if told(&squad).contains(&("ClearRoom".to_string(), "done")) {
            p = slots.iter().map(|&s| sim.players[s].player.pos).collect();
            break;
        }
    }
    assert!(!p.is_empty(), "{:?}", told(&squad));
    assert!(detail_of(&squad, "info").iter().any(|d| d.contains("5 of 6 to sectors")), "{:?}", detail_of(&squad, "info"));
    for q in &p[..5] {
        assert!((flat(*q, at) - 180.0).abs() < 40.0, "the first five at sectors 180 from the point: {p:?}");
    }
    // The sixth stands at no sector: he kept behind the fifth, within the distance a follower waits at
    assert!(flat(p[5], p[4]) <= crate::sim::squad::WAIT_WITHIN, "the sixth follows the fifth within {}: {p:?}", crate::sim::squad::WAIT_WITHIN);
}

// Under the elite AI a team of six clears a room too: every one of the six inside it when it is done
#[test]
fn six_men_under_elite_enter_a_room_and_all_six_are_in_it() {
    let at = [0.0, 0.0, 200.0];
    let (mut sim, mut squad) = room(0);
    squad.set_ai(crate::sim::squad::RainbowAi::Elite, 5);
    squad.set_plan(0, &[], true);
    let mut t = squad.sibling();
    t.set_ai(crate::sim::squad::RainbowAi::Elite, 5);
    let spots: Vec<V3> = (0..6).map(|k| [-150.0 + 70.0 * k as f32, 0.0, -250.0]).collect();
    assert_eq!(t.raise_team(&mut sim, &spots, 0.0).len(), 6);
    t.set_plan(1, &[Step::ClearRoom { at }], false);
    squad.add_team(t);
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    let mut p: Vec<V3> = Vec::new();
    for _ in 0..(30.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        if told(&squad).contains(&("ClearRoom".to_string(), "done")) {
            p = slots.iter().map(|&s| sim.players[s].player.pos).collect();
            break;
        }
    }
    assert!(!p.is_empty(), "the clear never finished: {:?}", told(&squad));
    assert_eq!(p.len(), 6);
    // The sectors stand 180 from the point; the sixth keeps behind the fifth
    for (k, q) in p.iter().enumerate() {
        assert!(flat(*q, at) < 180.0 + crate::sim::squad::WAIT_WITHIN, "man {k} is in the room with the others: {p:?}");
    }
}

// Teams of six play a plan the same way led by the AI, led by the player and watched; and four of
// them (24 men, the player's among them) all come into the game once it has room for them
#[test]
fn six_man_teams_play_a_plan_ai_led_player_led_and_watched() {
    let to = [0.0, 0.0, 250.0];
    let steps = [mv(to[0], to[2])];
    // The game's events are the player's squad's, whichever team ran the step. The first of the
    // team is at the point and each of the six keeps in file behind the one ahead.
    let in_file = |sim: &Sim, t: &Squad, label: &str| {
        let at: Vec<V3> = t.members.iter().map(|m| sim.players[m.slot].player.pos).collect();
        assert!(flat(at[0], to) < 120.0, "{label}: the first at the point: {at:?}");
        assert!(at.windows(2).all(|p| flat(p[0], p[1]) < 200.0), "{label}: in file: {at:?}");
    };
    let arrived = |sim: &Sim, t: &Squad, main: &Squad, label: &str| {
        assert_eq!(t.members.len(), 6, "{label}");
        assert!(told(main).contains(&("MoveTo".to_string(), "done")), "{label}: {:?}", told(main));
        in_file(sim, t, label);
    };

    // 1. AI-led, beside three more teams of six: the player's (him and five) and two that wait
    let (mut sim, mut squad) = room(5);
    assert_eq!(squad.members.len() + 1, 6);
    sim.make_room_for(24);
    squad.set_plan(0, &[], true);
    // The team that runs the plan in the middle, the two that wait along the north wall, out of its way
    for (k, (x, z)) in [(-300.0f32, -100.0f32), (-450.0, 400.0), (150.0, 400.0)].into_iter().enumerate() {
        let mut t = squad.sibling();
        let spots: Vec<V3> = (0..6).map(|n| [x + 60.0 * n as f32, 0.0, z]).collect();
        assert_eq!(t.raise_team(&mut sim, &spots, 0.0).len(), 6, "team {} is raised whole", k + 1);
        t.set_plan(k as u32 + 1, if k == 0 { &steps } else { &[] }, false);
        squad.add_team(t);
    }
    assert_eq!(sim.players.iter().filter(|p| p.active).count(), 24);
    go(&mut sim, &mut squad, 20.0);
    arrived(&sim, &squad.others[0], &squad, "ai-led");

    // 2. The player's own team of six released to run its plan
    let (mut sim, mut squad) = room(5);
    squad.set_plan(0, &steps, false);
    go(&mut sim, &mut squad, 20.0);
    let mates = squad.members.len();
    assert_eq!(mates, 5);
    assert!(told(&squad).contains(&("MoveTo".to_string(), "done")), "player-led: {:?}", told(&squad));
    in_file(&sim, &squad, "player-led");

    // 3. Watched: the player observes, and his team of six plays its plan as an AI team
    let (mut sim, mut squad) = room(5);
    squad.set_plan(0, &steps, true);
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    go(&mut sim, &mut squad, 20.0);
    arrived(&sim, &squad.others[0], &squad, "watched");
}

// A team the player watches follows by the original's follow step as the player's own does: its members keep the man they
// follow, and each halts within 120 across of him
#[test]
fn a_watched_ai_led_teams_followers_use_the_follow_step() {
    let steps = [mv(0.0, 250.0)];
    let (mut sim, mut squad) = room(2);
    sim.original_brain = true;
    squad.set_plan(0, &steps, true);
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    go(&mut sim, &mut squad, 20.0);
    let team = &squad.others[0];
    let slots: Vec<usize> = team.members.iter().map(|m| m.slot).collect();
    assert_eq!(slots.len(), 3);
    assert_eq!(team.members[1].fol.following, Some(slots[0]));
    assert_eq!(team.members[2].fol.following, Some(slots[1]));
    let at: Vec<V3> = slots.iter().map(|&s| sim.players[s].player.pos).collect();
    assert!(flat(at[0], steps_at(&steps)) < 120.0, "the leader is at the point: {at:?}");
    // A follower halts within 120 of the man in front, or of his spot (at most 240 aside of him at this level)
    assert!(at.windows(2).all(|p| flat(p[0], p[1]) < 360.0), "each halts near the man in front or his spot: {at:?}");
}

fn steps_at(steps: &[Step]) -> V3 {
    match steps[0] {
        Step::MoveTo { at, .. } => at,
        _ => [0.0; 3],
    }
}

// A plan leg as the original walks it: a point is reached within 5 across, or within 36.25 when the leader moved this
// tick with his view 120 degrees or more off the way to it (he passed it)
#[test]
fn a_leg_point_is_reached_within_5_or_passed_within_36_with_the_view_turned_from_it() {
    let p = [0.0, 0.0, 0.0];
    let ahead = [0.0, -1.0];
    assert!(leg_arrived([4.0, 0.0, 0.0], ahead, false, p));
    assert!(!leg_arrived([6.0, 0.0, 0.0], ahead, false, p));
    // At 30: passed only when he moved and looks away from it (the point at -x, his view +x)
    assert!(leg_arrived([30.0, 0.0, 0.0], [1.0, 0.0], true, p));
    assert!(!leg_arrived([30.0, 0.0, 0.0], [1.0, 0.0], false, p));
    assert!(!leg_arrived([30.0, 0.0, 0.0], [-1.0, 0.0], true, p));
    assert!(!leg_arrived([37.0, 0.0, 0.0], [1.0, 0.0], true, p));
}

// Within 150 of a point with a next one: the point is done when the next lies within what is left of the 150, else the
// leader steers at the point that far along the way to the next
#[test]
fn the_leader_cuts_a_corner_150_ahead_along_the_way() {
    let p = [0.0, 0.0, 0.0];
    // 100 from P: 50 left; the next 40 on: P is done
    assert_eq!(corner_cut([100.0, 0.0, 0.0], p, [0.0, 0.0, 40.0]), Cut::Next);
    // the next 200 on: steer at 50 along the way to it
    assert_eq!(corner_cut([100.0, 0.0, 0.0], p, [0.0, 0.0, 200.0]), Cut::Carrot([0.0, 0.0, 50.0]));
    // Further than 150 from P: no cut
    assert_eq!(corner_cut([200.0, 0.0, 0.0], p, [0.0, 0.0, 200.0]), Cut::None);
    // The next is the point itself: done
    assert_eq!(corner_cut([100.0, 0.0, 0.0], p, p), Cut::Next);
}

/// The demo room's wall strips as a level's `.sht`: one area over the room, its floor at 0
fn strips(walls: Vec<crate::sht::Wall>) -> crate::sht::Sht {
    use crate::sht::{Area, Grid, Room, Sht};
    let bounds = [-500.0, -10.0, -500.0, 500.0, 300.0, 500.0];
    let floor_tris = crate::sht::tests::square(-500.0, -500.0, 500.0, 500.0, 0.0).to_vec();
    let grid = Grid { min: [-500.0, -500.0], max: [500.0, 500.0], cells: [1, 1], cover: vec![vec![]], walls: vec![(0..walls.len() as u16).collect()], floors: vec![] };
    let area = Area { name: "a".into(), bounds, levels: vec![1.0], nodes: vec![], links: vec![], chains: vec![], floor_tris: vec![0, 1], cover: vec![], grid };
    Sht { rooms: vec![Room { name: "1".into(), floor_tris, walls, areas: vec![area], floors: vec![], bounds, cells: [1; 3] }], links: vec![] }
}

/// A strip along x at `z`, 200 tall, that faces `face` along z
fn strip_at(z: f32, face: f32) -> crate::sht::Wall {
    crate::sht::Wall { flags: 0, bottom: 0.0, top: 200.0, from: [-450.0, z], to: [450.0, z], normal: [0.0, face] }
}

/// The team walks its MoveTos until the first is off its hands: where the leader stood then, and how it ended
fn first_leg_ends(sim: &mut Sim, squad: &mut Squad, seconds: f32) -> Option<(V3, &'static str)> {
    for _ in 0..(seconds / TICK).round() as usize {
        go(sim, squad, TICK);
        if let Some((_, what)) = told(squad).into_iter().find(|(step, _)| step == "MoveTo") {
            return Some((lead(sim, &squad.others[0]), what));
        }
    }
    None
}

// With the original's plan rules a point with no MoveTo after it is done once the leader is within a body's radius and
// 5 more of it, not at 90 short of it and not only on it
#[test]
fn a_last_point_is_done_within_41_of_it() {
    let to = [-300.0, 0.0, 250.0];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[mv(to[0], to[2])]);
    sim.plan_execution = true;
    let (at, what) = first_leg_ends(&mut sim, &mut squad, 15.0).expect("the leg ends");
    assert_eq!(what, "done");
    // (one tick's walk past the edge at most)
    assert!(flat(at, to) <= 41.25 && flat(at, to) > 41.25 - 12.0, "{at:?}");
}

// A point nearer a wall than a body can stand is moved off it to where one can, and is reached there
#[test]
fn a_point_by_a_wall_is_moved_off_it() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[mv(-300.0, 250.0)]);
    sim.plan_execution = true;
    // 26 off the wall: it moves to 36.75 off it, at 239.25
    sim.sht = Some(strips(vec![strip_at(276.0, -1.0)]));
    let (at, what) = first_leg_ends(&mut sim, &mut squad, 15.0).expect("the leg ends");
    assert_eq!(what, "done");
    let moved = [-300.0, 0.0, 239.25];
    assert!(flat(at, moved) <= 41.25 && flat(at, moved) > 41.25 - 12.0, "{at:?}");
}

// A wall strip stops a walking man on the side it faces and lets him through from behind, the AI's man and the player alike;
// without the rule the level's strips stop nobody
#[test]
fn a_wall_strip_stops_a_man_only_from_the_side_it_faces() {
    // He runs up +z from -200 for 2 seconds at a strip at z = 0, no face of the level anywhere near
    let ends = |rule: bool, face: f32, slot: usize| {
        let (mut sim, _) = two_teams(0, 1, (-300.0, -200.0), &[]);
        sim.wall_strips = rule;
        sim.sht = Some(strips(vec![strip_at(0.0, face)]));
        sim.players[slot].player = Player::new([-300.0, 0.0, -200.0]);
        let mut inputs = vec![Input::default(); sim.players.len()];
        inputs[slot] = Input { forward: true, run: true, yaw: crate::sim::quantize(0.0), ..Input::default() };
        for _ in 0..(2.0 / TICK) as usize {
            sim.tick(&inputs, TICK);
        }
        sim.players[slot].player.pos[2]
    };
    for slot in [HUMAN, HUMAN + 1] {
        let (stopped, through, old) = (ends(true, -1.0, slot), ends(true, 1.0, slot), ends(false, -1.0, slot));
        assert!((-40.0..=-36.0).contains(&stopped), "slot {slot} faced it and stopped at {stopped}");
        assert!(through > 40.0, "slot {slot} came from behind it and stopped at {through}");
        assert!(old > 40.0, "slot {slot} stopped at {old} without the rule");
    }
}

// A point two walls push back to where it was has no room for a body: it is dropped, and the plan goes on
#[test]
fn a_point_no_body_fits_at_is_dropped() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[mv(-300.0, 250.0)]);
    sim.plan_execution = true;
    sim.sht = Some(strips(vec![strip_at(270.0, -1.0), strip_at(213.25, 1.0)]));
    let (_, what) = first_leg_ends(&mut sim, &mut squad, 1.0).expect("the leg ends");
    assert_eq!(what, "skipped");
}

/// The watched team, with no plan, and a keyboard whose own file makes it a Download Files object
fn keyboard_to_order(mates: usize, at: V3) -> (Sim, Squad, usize) {
    let (mut sim, mut squad) = two_teams(mates, 1, (0.0, -50.0), &[]);
    sim.mission_objects = true;
    for p in &mut sim.players {
        p.electronics = 100.0;
    }
    sim.gadgets.objects.push(crate::gadget::MissionObject { mso_type: Some("Download Files".into()), ..keyboard(at) });
    let leader = squad.others[0].members[0].slot;
    (sim, squad, leader)
}

const KEYBOARD: V3 = [0.0, 100.0, 0.0];
const DOWNLOAD: Command = Command::TeamObject(2);

// ACTIONS: while watching, the leader of the team watched works the nearest object, of the type ordered
#[test]
fn a_watched_teams_leader_works_the_object_he_is_ordered_to() {
    let (mut sim, mut squad, leader) = keyboard_to_order(0, KEYBOARD);
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    go(&mut sim, &mut squad, 0.1);
    squad.command(&mut sim, leader, DOWNLOAD);
    until(&mut sim, &mut squad, 8.0, |s| s.is_working(leader));
    go(&mut sim, &mut squad, 4.0);
    assert!(sim.gadgets.objects[0].done);
}

#[test]
fn an_order_for_another_type_or_out_of_reach_is_dropped() {
    for (order, at) in [(Command::TeamObject(1), KEYBOARD), (DOWNLOAD, [0.0, 100.0, 600.0])] {
        let (mut sim, mut squad, leader) = keyboard_to_order(0, at);
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        go(&mut sim, &mut squad, 0.1);
        squad.command(&mut sim, leader, order);
        go(&mut sim, &mut squad, 8.0);
        assert!(!sim.gadgets.objects[0].done && !sim.is_working(leader), "{order:?}");
    }
    // A `~Manipulate` record is no object of an order
    let (mut sim, mut squad, leader) = keyboard_to_order(0, KEYBOARD);
    sim.gadgets.objects[0].name = "Keyboard~Manipulate".into();
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    go(&mut sim, &mut squad, 0.1);
    squad.command(&mut sim, leader, DOWNLOAD);
    go(&mut sim, &mut squad, 8.0);
    assert!(!sim.gadgets.objects[0].done);
    // Only the nearest object is asked, of whatever type: a farther one of the right type is not looked for
    let (mut sim, mut squad, leader) = keyboard_to_order(0, [0.0, 100.0, 300.0]);
    sim.gadgets.objects.push(crate::gadget::MissionObject { name: "Console".into(), mso_type: Some("Plant Bug".into()), ..keyboard([0.0, 100.0, 0.0]) });
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    go(&mut sim, &mut squad, 0.1);
    squad.command(&mut sim, leader, DOWNLOAD);
    go(&mut sim, &mut squad, 8.0);
    assert!(sim.gadgets.objects.iter().all(|o| !o.done));
}

// In the player's own team the second man does the work, the distance being the player's; a team of one drops it
#[test]
fn in_the_players_own_team_the_second_man_works_the_object_and_a_team_of_one_drops_it() {
    // (on the near side of the room's middle, where the man behind the player comes to it in the open)
    let (mut sim, mut squad, _) = keyboard_to_order(1, [0.0, 100.0, -150.0]);
    go(&mut sim, &mut squad, 0.1);
    let second = squad.members[0].slot;
    squad.command(&mut sim, HUMAN, DOWNLOAD);
    until(&mut sim, &mut squad, 8.0, |s| s.is_working(second));
    assert!(!sim.is_working(HUMAN));
    go(&mut sim, &mut squad, 4.0);
    assert!(sim.gadgets.objects[0].done);
    let (mut sim, mut squad, leader) = keyboard_to_order(0, KEYBOARD);
    go(&mut sim, &mut squad, 0.1);
    squad.command(&mut sim, HUMAN, DOWNLOAD);
    go(&mut sim, &mut squad, 6.0);
    assert!(!sim.gadgets.objects[0].done && !sim.is_working(leader) && !sim.is_working(HUMAN));
}

fn keyboard(pos: V3) -> crate::gadget::MissionObject {
    crate::gadget::MissionObject {
        action: "Download Files".into(), name: "Keyboard".into(), model: "keyboard.mso".into(), pos, turn: [0.0, 0.0, 0.0, 1.0], linked: vec![],
        done: false, minimum: Some(1.0), skill: Some(crate::mission::MsoSkill::Electronics), active: true, done_sound: None, destroyed: Default::default(), wear: Default::default(), mso_type: None, body: None }
}

// An object is walked to as a plan's point is: at the place a body has off the wall it stands by, and not at all where none has
#[test]
fn an_object_by_a_wall_is_worked_from_off_the_wall_and_one_no_body_fits_at_is_skipped() {
    let play = |walls: Vec<crate::sht::Wall>| {
        let steps = [Step::ManipulateObject { name: "Keyboard".into() }, mv(-300.0, 0.0)];
        let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &steps);
        sim.plan_execution = true;
        sim.mission_objects = true;
        sim.sht = Some(strips(walls));
        sim.gadgets.objects.push(keyboard([-300.0, 100.0, 250.0]));
        let mut furthest = f32::MIN;
        let mut skipped = false;
        for _ in 0..(8.0 / TICK) as usize {
            go(&mut sim, &mut squad, TICK);
            let man = squad.others[0].members[0].slot;
            furthest = furthest.max(sim.players[man].player.pos[2]);
            skipped |= told(&squad).iter().any(|(step, what)| step == "ManipulateObject" && *what == "skipped");
        }
        (sim.gadgets.objects[0].done, skipped, furthest)
    };
    let (done, skipped, furthest) = play(vec![strip_at(270.0, -1.0)]);
    assert!(done && !skipped, "by one wall: done {done}, skipped {skipped}, he went to {furthest}");
    let (done, skipped, _) = play(vec![strip_at(270.0, -1.0), strip_at(213.25, 1.0)]);
    assert!(!done && skipped, "between two walls: done {done}, skipped {skipped}");
}

// An object near the floor is in reach of a crouched man's eyes and of no standing man's: he who came crouched works it so
#[test]
fn a_man_works_an_object_in_the_posture_he_came_in() {
    let steps = [Step::Mode(RoeMode::SilentEngage), Step::Speed(RoeSpeed::Cautious), Step::ManipulateObject { name: "Keyboard".into() }];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &steps);
    sim.plan_execution = true;
    sim.mission_objects = true;
    sim.gadgets.objects.push(keyboard([-300.0, 10.0, 0.0]));
    go(&mut sim, &mut squad, 12.0);
    let man = squad.others[0].members[0].slot;
    assert!(sim.gadgets.objects[0].done, "his eye is at {:?} and he is at {:?}", sim.eye(man), sim.players[man].player.pos);
}

// In a corner narrower than a body the second wall's push stands, though the point is then nearer the first wall than a
// body can be: the point is not dropped
#[test]
fn a_point_pushed_from_wall_to_wall_stays() {
    let (mut sim, _) = two_teams(0, 1, (-300.0, -200.0), &[]);
    sim.sht = Some(strips(vec![strip_at(270.0, -1.0), strip_at(230.0, 1.0)]));
    let q = off_the_walls(&sim, [-300.0, 0.0, 250.0]).expect("it stays");
    assert!((q[2] - 266.75).abs() < 1e-3, "{q:?}");
}

// A point more than 150 over the leader's feet is not near him, however close across: he cuts no corner there
#[test]
fn a_point_150_over_his_feet_has_no_corner_cut() {
    let done_at = |y: f32| {
        let steps = [Step::MoveTo { at: [-300.0, y, 200.0], flag: 0 }, mv(0.0, 200.0)];
        let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &steps);
        sim.plan_execution = true;
        first_leg_ends(&mut sim, &mut squad, 15.0).expect("the leg ends").0
    };
    // At the plan's height and 10 more: 90 + 10 lets him cut from 111 across, 141 + 10 from nowhere
    let far = done_at(141.0);
    assert!(flat(far, [-300.0, 0.0, 200.0]) <= 41.25 && far[0] < -295.0, "{far:?}");
    let cut = done_at(0.0);
    assert!(cut[0] > -290.0, "he cut the corner: {cut:?}");
}

/// An AI team of two in the first room of `clear_course`, a shut door 90 wide between it and the second, and the plan `steps`;
/// the leader stands 50 before the door and has walked into it
fn at_a_shut_door(steps: &[Step], follower: V3) -> (Sim, Squad, usize, usize) {
    let (mut sim, mut squad) = clear_course();
    sim.players[HUMAN].player.pos = [-450.0, 0.0, -400.0];
    squad.set_plan(0, &[], true);
    let mut t = squad.sibling();
    assert_eq!(t.raise_team(&mut sim, &[[-230.0, 0.0, 0.0], follower], 0.0).len(), 2);
    t.set_plan(1, steps, false);
    squad.add_team(t);
    add_door(&mut sim, [-180.0, 0.0, -45.0]);
    sim.doors.last_mut().unwrap().center_local = [0.0, 100.0, 45.0];
    sim.plan_execution = true;
    let (l, f) = (squad.others[0].members[0].slot, squad.others[0].members[1].slot);
    // (a tick, so that the game knows them for AI men)
    go(&mut sim, &mut squad, TICK);
    sim.players[l].door_met = Some(0);
    (sim, squad, l, f)
}

// A leader whose way on is through a shut door he has walked into waits there for his team, then opens it
#[test]
fn a_leader_at_a_shut_door_gathers_his_team_and_then_opens_it() {
    let (mut sim, mut squad, l, f) = at_a_shut_door(&[mv(0.0, 0.0)], [-450.0, 0.0, 300.0]);
    for _ in 0..(0.5 / TICK) as usize {
        // The follower is kept away
        sim.players[f].player.pos = [-450.0, 0.0, 300.0];
        go(&mut sim, &mut squad, TICK);
        assert!(!sim.door_states[0].opening, "the door opens before the team is there");
    }
    assert!(flat(sim.players[l].player.pos, [-230.0, 0.0, 0.0]) < 20.0, "he waits at the door: {:?}", sim.players[l].player.pos);
    assert_eq!(squad.others[0].team_caption(Some(&mv(0.0, 0.0))).map(|c| c.0), Some(STACKING_KEY));
    sim.players[f].player.pos = [-330.0, 0.0, 0.0];
    let mut opened = false;
    for _ in 0..(2.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        opened |= sim.door_states[0].opening;
    }
    assert!(opened, "he opens it once they are there");
}

// Under orders not to shoot, a man who sees a terrorist is in no fight: the leader does not wait for him for good at the door
#[test]
fn a_leader_at_a_shut_door_does_not_wait_for_a_man_who_may_not_shoot_the_one_he_sees() {
    for (mode, opens) in [(crate::plan::RoeMode::Recon, true), (crate::plan::RoeMode::Engage, false)] {
        let (mut sim, mut squad, l, _) = at_a_shut_door(&[mv(0.0, 0.0)], [-330.0, 0.0, 0.0]);
        sim.original_brain = true;
        squad.others[0].team.mode = mode;
        let foe = [-300.0, 120.0, 400.0];
        let mut opened = false;
        for _ in 0..(2.0 / TICK) as usize {
            sim.players[l].door_met = Some(0);
            squad.others[0].members[1].target = Some(crate::sim::squad::Held { npc: 0, aim: foe, seen_at: sim.time });
            go(&mut sim, &mut squad, TICK);
            opened |= sim.door_states[0].opening;
        }
        assert_eq!(opened, opens, "{mode:?}");
    }
}

// So with an Elite team on recon, which fires only when fired upon
#[test]
fn an_elite_leader_on_recon_does_not_wait_for_a_man_who_only_sees_a_terrorist() {
    for (mode, opens) in [(crate::plan::RoeMode::Recon, true), (crate::plan::RoeMode::Engage, false)] {
        let (sim, mut squad, _, _) = at_a_shut_door(&[mv(0.0, 0.0)], [-330.0, 0.0, 0.0]);
        squad.set_ai(RainbowAi::Elite, 3);
        squad.others[0].set_ai(RainbowAi::Elite, 3);
        let foe = [-300.0, 120.0, 400.0];
        // (his orders as his own brain has just put them, and one he sees)
        squad.others[0].team.mode = mode;
        let team = &mut squad.others[0];
        team.think_elite(&sim, usize::MAX);
        team.members[1].target = Some(crate::sim::squad::Held { npc: 0, aim: foe, seen_at: sim.time });
        let slot = team.members[1].slot;
        assert_eq!(!team.busy(&sim, slot), opens, "{mode:?}");
    }
}

// An Elite leader gathers his men at a shut door as the original's does, and opens it once they are there
#[test]
fn an_elite_leader_at_a_shut_door_opens_it_once_his_man_is_there() {
    let (mut sim, mut squad, l, _) = at_a_shut_door(&[mv(0.0, 0.0)], [-330.0, 0.0, 0.0]);
    squad.set_ai(RainbowAi::Elite, 3);
    squad.others[0].set_ai(RainbowAi::Elite, 3);
    // (a team that has been Elite from the start)
    squad.others[0].members[1].on_follow = false;
    let mut opened = false;
    for _ in 0..(2.0 / TICK) as usize {
        sim.players[l].door_met = Some(0);
        go(&mut sim, &mut squad, TICK);
        opened |= sim.door_states[0].opening;
    }
    assert!(opened);
}

// An Elite leader who is moved out of reach of the shut door he ran into walks on to it again, rather than press at it from there
#[test]
fn an_elite_leader_moved_out_of_reach_of_his_door_walks_up_to_it_again() {
    let (mut sim, mut squad, l, f) = at_a_shut_door(&[mv(0.0, 0.0)], [-330.0, 0.0, 0.0]);
    squad.set_ai(RainbowAi::Elite, 3);
    squad.others[0].set_ai(RainbowAi::Elite, 3);
    let door = sim.players[l].player.pos;
    let back = [door[0] - 250.0, door[1], door[2]];
    for _ in 0..(1.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        if squad.others[0].team.cur.as_ref().is_some_and(|r| r.leg_door.is_some_and(|d| d.gathered)) {
            break;
        }
    }
    assert!(squad.others[0].team.cur.as_ref().is_some_and(|r| r.leg_door.is_some_and(|d| d.gathered)), "they gather at the door");
    sim.players[l].player.pos = back;
    sim.players[f].player.pos = [back[0] - 100.0, back[1], back[2]];
    sim.door_states[0] = Default::default();
    // (the level has no leaf to stop him there)
    let mut nearest = f32::INFINITY;
    for _ in 0..(2.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        nearest = nearest.min(flat(sim.players[l].player.pos, door));
    }
    assert!(nearest < 50.0, "he stays {nearest:.0} from it, at {:?}", sim.players[l].player.pos);
}

// What a step of the team's has a man do he does whichever brain he has: he walks backward off a door's leaf, and stays crouched at
// an object he works crouched
#[test]
fn an_elite_man_steps_back_and_stays_crouched_as_the_teams_step_has_him() {
    let (mut sim, mut squad) = two_teams(0, 1, (0.0, -300.0), &[]);
    squad.others[0].set_ai(RainbowAi::Elite, 3);
    let slot = squad.others[0].members[0].slot;
    sim.players[slot].player.crouched = true;
    let team = &mut squad.others[0];
    team.scripts = vec![Script { slot, yaw: 0.0, pitch: 0.0, grenade: false, fire: false, gun: false, use_key: false, back: true, ahead: false, as_he_is: true, lean: 0, keep_pace: false, reload: false }];
    let input = team.think_elite(&sim, usize::MAX).inputs[slot];
    assert!(input.back && input.crouch, "{input:?}");
}

// The walk off a leaf is at the man's own pace under the Elite brain too
#[test]
fn an_elite_man_backs_off_a_leaf_at_his_own_pace() {
    let (mut sim, mut squad) = two_teams(0, 1, (0.0, -300.0), &[]);
    squad.others[0].set_ai(RainbowAi::Elite, 3);
    let slot = squad.others[0].members[0].slot;
    let team = &mut squad.others[0];
    // Engaging at the normal speed, the team's leader walks
    (team.order, team.team.owns_order) = (Order::Go { point: [0.0, 0.0, 300.0], reached: false }, true);
    (team.team.mode, team.team.speed) = (RoeMode::Engage, RoeSpeed::Normal);
    team.scripts = vec![Script { slot, yaw: 0.0, pitch: 0.0, grenade: false, fire: false, gun: false, use_key: false, back: true, ahead: false, as_he_is: false, lean: 0, keep_pace: true, reload: false }];
    let input = team.think_elite(&sim, usize::MAX).inputs[slot];
    assert!(input.back && !input.run, "{input:?}");
}

// An Elite man stands further off the man in front than the original's does: standing there he counts as gathered
#[test]
fn an_elite_man_who_stands_where_he_waits_counts_as_gathered_at_a_door() {
    let (mut sim, mut squad, l, f) = at_a_shut_door(&[mv(0.0, 0.0)], [-330.0, 0.0, 0.0]);
    squad.set_ai(RainbowAi::Elite, 3);
    squad.others[0].set_ai(RainbowAi::Elite, 3);
    // (beside him, where no spot of the file behind him is near)
    let at = sim.players[l].player.pos;
    let beside = [at[0], 0.0, at[2] + crate::sim::squad::WAIT_WITHIN - 2.0];
    let mut opened = false;
    for _ in 0..(2.0 / TICK) as usize {
        sim.players[l].door_met = Some(0);
        sim.players[f].player.pos = beside;
        squad.others[0].members[0].fol.way = Some(yaw_of([0.0, 0.0, 1.0]));
        go(&mut sim, &mut squad, TICK);
        opened |= sim.door_states[0].opening;
    }
    assert!(opened);
}

// A leaf on its way that he runs into is a door in his way as a shut one is: he stands and waits for it, and goes on once it is open
#[test]
fn a_leader_who_runs_into_a_leaf_on_its_way_waits_for_it() {
    let (mut sim, mut squad, l, _) = at_a_shut_door(&[mv(0.0, 0.0)], [-300.0, 0.0, 0.0]);
    sim.original_brain = true;
    let at = sim.players[l].player.pos;
    for _ in 0..(1.0 / TICK) as usize {
        sim.door_states[0] = crate::door::DoorState { open: 0.3, opening: true, ..Default::default() };
        go(&mut sim, &mut squad, TICK);
    }
    assert!(flat(sim.players[l].player.pos, at) < 20.0, "he walks on: {:?}", sim.players[l].player.pos);
    sim.door_states[0] = crate::door::DoorState { open: 1.0, opening: true, ..Default::default() };
    go(&mut sim, &mut squad, 1.5);
    assert!(sim.players[l].player.pos[0] > -100.0, "he waits at the open door: {:?}", sim.players[l].player.pos);
}

// A door met on the way to a point of the room he is in: the point is dropped, and the door stays shut
#[test]
fn a_door_met_before_a_point_in_his_own_room_stays_shut() {
    let (mut sim, mut squad, _, _) = at_a_shut_door(&[mv(-400.0, 300.0), Step::WaitFor { code: 1 }], [-300.0, 0.0, 0.0]);
    go(&mut sim, &mut squad, 3.0 * TICK);
    assert!(told(&squad).contains(&("MoveTo".to_string(), "done")), "{:?}", told(&squad));
    go(&mut sim, &mut squad, 1.0);
    assert!(!sim.door_states[0].opening && sim.door_states[0].open == 0.0);
}

// One run into a door drops one point: the next one is walked to, unless he runs into the door again on his way there
#[test]
fn a_door_he_ran_into_once_drops_one_point_of_his_own_room() {
    let (mut sim, mut squad, l, _) = at_a_shut_door(&[mv(-400.0, 300.0), mv(-400.0, -300.0), Step::WaitFor { code: 1 }], [-300.0, 0.0, 0.0]);
    go(&mut sim, &mut squad, 3.0 * TICK);
    let dropped = told(&squad).iter().filter(|t| **t == ("MoveTo".to_string(), "done")).count();
    assert_eq!(dropped, 1, "{:?}", told(&squad));
    go(&mut sim, &mut squad, 3.0);
    assert!(flat(sim.players[l].player.pos, [-400.0, 0.0, -300.0]) < 60.0, "he walks to the second: {:?}", sim.players[l].player.pos);
}

// A follower who walks into a shut door between him and the man in front opens it himself, and nobody gathers for it
#[test]
fn a_follower_opens_a_shut_door_he_meets() {
    let (mut sim, mut squad, l, f) = at_a_shut_door(&[Step::WaitFor { code: 1 }], [-230.0, 0.0, 0.0]);
    sim.original_brain = true;
    sim.players[l].door_met = None;
    sim.players[l].player.pos = [100.0, 0.0, 0.0];
    sim.players[f].player.pos = [-230.0, 0.0, 0.0];
    sim.players[f].door_met = Some(0);
    let mut opened = false;
    for _ in 0..(1.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        opened |= sim.door_states[0].opening;
        assert!(!squad.others[0].regrouping());
    }
    assert!(opened, "{:?}", sim.players[f].player.pos);
}

// A shut door he ran into and then walked away from is no longer in his way
#[test]
fn a_door_walked_away_from_is_forgotten() {
    let (mut sim, _, l, _) = at_a_shut_door(&[Step::WaitFor { code: 1 }], [-230.0, 0.0, 0.0]);
    assert_eq!(sim.players[l].door_met, Some(0));
    let tick = |sim: &mut Sim, input: Input| {
        let inputs: Vec<Input> = (0..sim.players.len()).map(|k| if k == l { input } else { Input::default() }).collect();
        sim.tick(&inputs, TICK);
    };
    tick(&mut sim, Input::default());
    assert_eq!(sim.players[l].door_met, Some(0), "standing at it he still means to open it");
    let mut away = Input { back: true, ..Input::default() };
    away.set_look(yaw_of([1.0, 0.0, 0.0]), 0.0);
    tick(&mut sim, away);
    assert_eq!(sim.players[l].door_met, None);
}

// The rooms are the level file's own, those no portal of the level names among them: with him and the man in front in one of
// them he leaves the shut door he ran into alone, and with the two in different ones he opens it
#[test]
fn a_follower_leaves_a_shut_door_alone_in_the_room_of_the_man_in_front() {
    let opened = |parted: bool| {
        let (mut sim, mut squad, l, f) = at_a_shut_door(&[Step::WaitFor { code: 1 }], [-230.0, 0.0, 0.0]);
        let mut sht = strips(vec![]);
        if parted {
            let room = |x0: f32, x1: f32, like: &crate::sht::Room| {
                let mut r = like.clone();
                r.floor_tris = crate::sht::tests::square(x0, -500.0, x1, 500.0, 0.0).into_iter().collect();
                r.areas[0].floor_tris = (0..r.floor_tris.len() as u16).collect();
                r.areas[0].bounds = [x0, -10.0, -500.0, x1, 600.0, 500.0];
                r.bounds = r.areas[0].bounds;
                r
            };
            sht.rooms = vec![room(-500.0, 0.0, &sht.rooms[0]), room(0.0, 500.0, &sht.rooms[0])];
        }
        for r in &mut sht.rooms {
            r.name = "yard".into();
        }
        sim.sht = Some(sht);
        sim.players[l].door_met = None;
        sim.players[l].player.pos = [100.0, 0.0, 0.0];
        sim.players[f].player.pos = [-230.0, 0.0, 0.0];
        sim.players[f].door_met = Some(0);
        assert_eq!((sim.sht_floor_room([100.0, 0.0, 0.0]), sim.sht_floor_room([-230.0, 0.0, 0.0])), (None, None), "no portal names them");
        squad.others[0].scripts.clear();
        for m in &mut squad.others[0].members {
            m.on_follow = true;
        }
        let up: Vec<usize> = vec![l, f];
        let mut team = squad.others.remove(0);
        team.followers_open_doors(&sim, &up);
        !team.scripts.is_empty()
    };
    assert!(opened(true), "two rooms");
    assert!(!opened(false), "one room");
}

// A body that walks into a level's shut door has met it; one that walks away from it, or stands off it, has not
#[test]
fn on_cl01_a_body_meets_the_shut_door_it_walks_into() {
    let Some((mut sim, _)) = cl01_at_the_106_door() else { return };
    let at = sim.players[HUMAN].player.pos;
    let off = |d: &Doorway, by: f32| [d.centre[0] + d.normal[0] * by, d.centre[1], d.centre[2] + d.normal[2] * by];
    let open_floor = |p: V3| sim.world.ground_at(p[0], p[2], p[1] + 100.0).is_some_and(|y| (y - p[1]).abs() < 20.0);
    let (d, doors) = (0..sim.doors.len())
        .filter(|&k| door_is_shut(&sim, k) && !sim.doors[k].auto)
        .filter_map(|k| doorway_near(&sim, sim.doors[k].center(0.0), at).filter(|(_, doors)| doors.contains(&k)))
        .find(|(d, _)| [40.0, 80.0, 120.0].iter().all(|&by| open_floor(off(d, by))))
        .expect("a doorway with a floor before it");
    let front = [d.centre[0] + d.normal[0] * 120.0, d.centre[1], d.centre[2] + d.normal[2] * 120.0];
    let floor = sim.world.ground_at(front[0], front[2], front[1] + 100.0).unwrap();
    sim.players[HUMAN].player = Player::new([front[0], floor, front[2]]);
    let yaw = yaw_of([-d.normal[0], 0.0, -d.normal[2]]);
    let walk = |sim: &mut Sim| {
        let mut input = Input { forward: true, ..Input::default() };
        input.set_look(yaw, 0.0);
        sim.tick(&[input], TICK);
    };
    walk(&mut sim);
    assert_eq!(sim.players[HUMAN].door_met, None, "he is not at it yet");
    for _ in 0..90 {
        walk(&mut sim);
    }
    assert!(sim.players[HUMAN].door_met.is_some_and(|k| doors.contains(&k)), "{:?} of {doors:?}", sim.players[HUMAN].door_met);
}

// The man in front has climbed a ledge: the one behind walks straight at the point he left up there and presses use to
// climb after him; behind a wall he goes by the route
#[test]
fn a_follower_climbs_the_ledge_the_man_in_front_climbed() {
    let step = |high: f32, far: f32| {
        let (mut sim, squad) = two_teams(0, 2, (-300.0, -200.0), &[]);
        let (l, f) = (squad.others[0].members[0].slot, squad.others[0].members[1].slot);
        // The floor past z = 50 is `high` over the one before it, with the strip of its edge between them
        let mut sht = strips(vec![crate::sht::Wall { top: high, ..strip_at(50.0, -1.0) }]);
        let room = &mut sht.rooms[0];
        room.floor_tris = crate::sht::tests::square(-500.0, -500.0, 500.0, 50.0, 0.0).into_iter().chain(crate::sht::tests::square(-500.0, 50.0, 500.0, 500.0, high)).collect();
        room.areas[0].floor_tris = vec![0, 1, 2, 3];
        room.areas[0].bounds = [-500.0, -10.0, -500.0, 500.0, 600.0, 500.0];
        room.bounds = room.areas[0].bounds;
        sim.sht = Some(sht);
        // He has walked on from the edge, and left a point there
        sim.players[l].player.pos = [-300.0, high, 400.0];
        let mut st = follow::State { following: Some(l), ..Default::default() };
        st.trail.points.push_back([-300.0, high, far]);
        sim.players[f].player.pos = [-300.0, 0.0, 0.0];
        follow::step(&mut st, &follow::Ctx {
            sim: &sim, feet: [-300.0, 0.0, 0.0], front: l, man: follow::Man::player(&sim, l, Some(false)), front_side: 0, front_way: None, level: 2, place: 1, count: 2, speed: RoeSpeed::Normal, no_straight: false, followed_hostage: false, followers_run: false, me_hostage: false, hold: false,
        })
    };
    // Near the point, and further from it than 150
    for far in [100.0, 180.0] {
        match step(100.0, far) {
            follow::Step::Walk { target, press, .. } => assert!(press && target == [-300.0, 100.0, far], "{target:?} {press}"),
            _ => panic!("he does not walk at the ledge from {far}"),
        }
    }
    assert!(matches!(step(300.0, 100.0), follow::Step::Path { .. }), "too high to climb");
}

// A point the man in front left nearer a wall than a body can stand is walked to off the wall; one where no body fits is
// dropped, and the next one is taken the tick after
#[test]
fn a_follower_takes_a_point_by_a_wall_off_the_wall_and_drops_one_no_body_fits_at() {
    let (left, next) = ([-300.0, 0.0, 250.0], [-300.0, 0.0, 100.0]);
    let play = |walls: Vec<crate::sht::Wall>| {
        let (mut sim, squad) = two_teams(0, 2, (-300.0, -200.0), &[]);
        let (l, f) = (squad.others[0].members[0].slot, squad.others[0].members[1].slot);
        sim.sht = Some(strips(walls));
        // Out of his reach, so that he goes by the points
        sim.players[l].player.pos = [300.0, 400.0, 400.0];
        let feet = [-300.0, 0.0, 150.0];
        sim.players[f].player.pos = feet;
        let mut st = follow::State { following: Some(l), ..Default::default() };
        st.trail.points.extend([left, next]);
        let step = follow::step(&mut st, &follow::Ctx {
            sim: &sim, feet, front: l, man: follow::Man::player(&sim, l, Some(false)), front_side: 0, front_way: None, level: 2, place: 1, count: 2, speed: RoeSpeed::Normal, no_straight: false, followed_hostage: false, followers_run: false, me_hostage: false, hold: false,
        });
        (step, st.trail.points.front().copied())
    };
    match play(vec![strip_at(270.0, -1.0)]) {
        (follow::Step::Walk { target, .. }, Some(head)) => assert!((target[2] - 233.25).abs() < 1e-3 && head == left, "{target:?} {head:?}"),
        (_, head) => panic!("he does not walk at the point: {head:?}"),
    }
    let (step, head) = play(vec![strip_at(270.0, -1.0), strip_at(213.25, 1.0)]);
    assert!(matches!(step, follow::Step::Stand) && head == Some(next), "{head:?}");
}

// Nothing in his way a leader walks straight at his leg's point, over a low ledge too; a wall in it sends him by his route
#[test]
fn a_leader_walks_straight_at_his_point_unless_a_wall_is_in_the_way() {
    let straight = |top: Option<f32>| {
        let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[mv(-300.0, 250.0)]);
        sim.plan_execution = true;
        sim.sht = Some(strips(top.map(|top| crate::sht::Wall { top, ..strip_at(0.0, -1.0) }).into_iter().collect()));
        go(&mut sim, &mut squad, 0.5);
        squad.others[0].go_straight
    };
    assert_eq!(straight(None), Some(false));
    assert_eq!(straight(Some(60.0)), Some(true));
    assert_eq!(straight(Some(200.0)), None);
}

// A leader sent by a route to his point walks it to its end: a spot on the way that seems to see the point does not turn him
// off it, and so back again at the next spot that does not. A new point is asked about afresh
#[test]
fn a_leader_on_a_route_to_his_point_stays_on_it() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[mv(-300.0, 250.0)]);
    sim.plan_execution = true;
    sim.sht = Some(strips(vec![strip_at(0.0, -1.0)]));
    go(&mut sim, &mut squad, 0.2);
    assert_eq!(squad.others[0].go_straight, None, "the wall is in the way");
    sim.sht = Some(strips(vec![]));
    go(&mut sim, &mut squad, 0.2);
    assert_eq!(squad.others[0].go_straight, None, "he keeps to his route");
    squad.others[0].team.cur.as_mut().expect("the leg runs").node = Some([-300.0, 10.0, 150.0]);
    go(&mut sim, &mut squad, 0.2);
    assert_eq!(squad.others[0].go_straight, Some(false), "another point");
}

// A leader who stands nearer a wall than a body can walks out to where one fits before he goes on
#[test]
fn a_leader_too_near_a_wall_walks_off_it_first() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[mv(-300.0, 250.0)]);
    sim.plan_execution = true;
    // The strip faces -x, 20 from him
    sim.sht = Some(strips(vec![crate::sht::Wall { from: [-215.0, 0.0], to: [-215.0, -450.0], normal: [-1.0, 0.0], ..strip_at(0.0, 1.0) }]));
    let l = squad.others[0].members[0].slot;
    sim.players[l].player.pos = [-235.0, 0.0, -200.0];
    go(&mut sim, &mut squad, 0.2);
    let at = sim.players[l].player.pos;
    assert!(at[0] < -245.0, "off the wall: {at:?}");
    go(&mut sim, &mut squad, 6.0);
    assert!(told(&squad).contains(&("MoveTo".to_string(), "done")), "{:?} {:?}", told(&squad), sim.players[l].player.pos);
}

// A post held for a go code says which until it comes, and only once the team is at it
#[test]
fn a_post_names_the_go_code_it_waits_for() {
    let (mut sim, mut squad) = covering(1);
    assert!(squad.others[0].team.at_post());
    assert_eq!(squad.others[0].team.post_code(), Some(1));
    squad.others[0].team.cur.as_mut().unwrap().came = Some(sim.time);
    assert_eq!(squad.others[0].team.post_code(), None);
    let (mut sim2, mut walking) = two_teams(0, 1, (-300.0, -200.0), &[Step::Cover { at: [-300.0, 0.0, 250.0], watch: [300.0, 0.0, 250.0], code: 1 }]);
    sim2.plan_execution = true;
    go(&mut sim2, &mut walking, 0.3);
    assert!(!walking.others[0].team.at_post() && walking.others[0].team.post_code().is_none());
    go(&mut sim, &mut squad, TICK);
}

// A ladder's wall across his way is climbed: he does not walk straight at a point above or below it
#[test]
fn a_ladder_across_the_way_is_no_straight_way() {
    assert!(crossed([0.0, 0.0], [10.0, 0.0], [5.0, -5.0], [5.0, 5.0]));
    assert!(!crossed([0.0, 0.0], [10.0, 0.0], [15.0, -5.0], [15.0, 5.0]));
    let Some((mut sim, _, _)) = cl01_plan() else { return };
    sim.sht = crate::sht::read_with_planes(std::path::Path::new("data/map/cl01/cl01.map"), &sim.level).ok();
    let sht = sim.sht.as_ref().expect("cl01's .sht");
    let mut checked = 0;
    for (_, w) in sht.ladder_walls() {
        let mid = [(w.from[0] + w.to[0]) * 0.5, (w.from[1] + w.to[1]) * 0.5];
        let foot = [mid[0] + w.normal[0] * 60.0, w.bottom + 20.0, mid[1] + w.normal[1] * 60.0];
        let head = [mid[0] - w.normal[0] * 60.0, w.top + 20.0, mid[1] - w.normal[1] * 60.0];
        let (Some(f), Some(h)) = (floor_of(&sim, foot), floor_of(&sim, head)) else { continue };
        if h[1] - f[1] < 175.0 {
            continue;
        }
        checked += 1;
        assert_eq!(leg_way(&sim, foot, head), None, "{w:?}");
        assert_eq!(leg_way(&sim, head, foot), None, "{w:?}");
    }
    assert!(checked > 0);
}

// A plan's leader does not wait on his way for a man far behind him: only a regroup, a door or a post gathers the team
#[test]
fn a_leader_on_a_plan_leg_waits_for_no_straggler() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -300.0), &[mv(-300.0, 400.0)]);
    sim.plan_execution = true;
    let f = squad.others[0].members[1].slot;
    for _ in 0..(3.0 / TICK) as usize {
        sim.players[f].player.pos = [450.0, 0.0, -450.0];
        go(&mut sim, &mut squad, TICK);
    }
    assert!(lead(&sim, &squad.others[0])[2] > 200.0, "he waits: {:?}", lead(&sim, &squad.others[0]));
}

// The next point is taken for this one only when his own way to it is clear, not only the way between the two
#[test]
fn a_corner_is_not_cut_through_a_wall_between_him_and_the_next_point() {
    let p = [-300.0, 0.0, 200.0];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[mv(p[0], p[2]), mv(-250.0, 200.0)]);
    sim.plan_execution = true;
    sim.sht = Some(strips(vec![crate::sht::Wall { from: [-262.0, 150.0], to: [-150.0, 150.0], ..strip_at(150.0, -1.0) }]));
    let (at, what) = first_leg_ends(&mut sim, &mut squad, 15.0).expect("the leg ends");
    assert_eq!(what, "done");
    assert!(flat(at, p) < 80.0, "he took the next point through the wall: {at:?}");
}

// Near a point from which the level has no way to the next MoveTo he drops it, and looks for a way to the next from where he is
#[test]
fn a_point_with_no_way_on_to_the_next_is_dropped_150_short_of_it() {
    let to = [-300.0, 0.0, 200.0];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[mv(to[0], to[2]), mv(-300.0, 420.0)]);
    sim.plan_execution = true;
    sim.sht = Some(strips(vec![strip_at(300.0, -1.0), strip_at(300.0, 1.0)]));
    let (at, what) = first_leg_ends(&mut sim, &mut squad, 15.0).expect("the leg ends");
    assert_eq!(what, "skipped");
    assert!((130.0..=150.0).contains(&flat(at, to)), "{at:?}");
}

// No clock gives a leg up while it has a way: a leader who made no headway for long goes on
#[test]
fn no_clock_gives_up_a_point_that_has_a_route() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[mv(-300.0, 250.0)]);
    sim.plan_execution = true;
    go(&mut sim, &mut squad, 0.5);
    let now = sim.time;
    let r = squad.others[0].team.cur.as_mut().expect("the step is under way");
    r.best = 0.0;
    r.best_at = now - (LEG_PATIENCE + 5.0);
    go(&mut sim, &mut squad, 1.0);
    assert!(!detail_of(&squad, "skipped").iter().any(|d| d.contains("no headway")), "{:?}", told(&squad));
}

// The elite teams walk a plan's legs as the others do: a leader who stopped 70 short of his point never came within the
// 5 that finish it, and his team stood there for good
#[test]
fn an_elite_leader_comes_within_5_of_the_last_point() {
    let to = [-300.0, 0.0, 250.0];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[mv(to[0], to[2])]);
    sim.plan_execution = true;
    squad.set_ai(RainbowAi::Elite, 3);
    squad.others[0].set_ai(RainbowAi::Elite, 3);
    go(&mut sim, &mut squad, 15.0);
    assert!(told(&squad).contains(&("MoveTo".to_string(), "done")), "{:?}, {:?}", lead(&sim, &squad.others[0]), told(&squad));
    // (a point with no MoveTo after it is done within a body's radius and 5 more)
    assert!(flat(lead(&sim, &squad.others[0]), to) <= LEG_NEAR + 1.0, "{:?}", lead(&sim, &squad.others[0]));
}

// Every point of a plan, with men behind the leader
#[test]
fn an_elite_team_walks_a_plan_of_several_points_to_its_end() {
    let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -200.0), &[mv(-300.0, 250.0), mv(-60.0, 250.0), mv(-60.0, 100.0)]);
    sim.plan_execution = true;
    squad.set_ai(RainbowAi::Elite, 3);
    squad.others[0].set_ai(RainbowAi::Elite, 3);
    go(&mut sim, &mut squad, 30.0);
    assert_eq!(told(&squad).iter().filter(|(s, w)| s == "MoveTo" && *w == "done").count(), 3, "{:?}, {:?}", lead(&sim, &squad.others[0]), told(&squad));
}

// Nor does an elite leader on his way wait for a man far behind him
#[test]
fn an_elite_leader_on_a_plan_leg_waits_for_no_straggler() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -300.0), &[mv(-300.0, -100.0)]);
    sim.plan_execution = true;
    squad.set_ai(RainbowAi::Elite, 3);
    squad.others[0].set_ai(RainbowAi::Elite, 3);
    let f = squad.others[0].members[1].slot;
    for _ in 0..(1.5 / TICK) as usize {
        sim.players[f].player.pos = [450.0, 0.0, 450.0];
        go(&mut sim, &mut squad, TICK);
    }
    assert!(lead(&sim, &squad.others[0])[2] > -200.0, "he waits: {:?}", lead(&sim, &squad.others[0]));
}

// With a clear way but for a ledge a leader of either kind walks straight at his point and climbs it, though his grid has no
// way up there
#[test]
fn a_leader_of_either_ai_climbs_the_ledge_on_his_straight_way() {
    crate::ledge::TEST_TRAVEL.with(|t| t.set(Some(crate::ledge::Travel { frames: 76.0, forward: 1.07, up: 1.157 })));
    for ai in [RainbowAi::Original, RainbowAi::Elite] {
        let (mut sim, mut squad) = two_teams(0, 1, (0.0, -300.0), &[Step::MoveTo { at: [0.0, 90.0, 100.0], flag: 1 }]);
        squad.set_ai(ai, 7);
        squad.others[0].set_ai(ai, 7);
        (sim.ledge_climb, sim.ledge_measure, sim.plan_execution) = (true, true, true);
        sim.world.add_ledge(-100.0, 90.0, 200.0, 300.0);
        let mut sht = strips(vec![crate::sht::Wall { top: 90.0, ..strip_at(-100.0, -1.0) }]);
        let room = &mut sht.rooms[0];
        room.floor_tris = crate::sht::tests::square(-500.0, -500.0, 500.0, -100.0, 0.0).into_iter().chain(crate::sht::tests::square(-500.0, -100.0, 500.0, 500.0, 90.0)).collect();
        room.areas[0].floor_tris = vec![0, 1, 2, 3];
        sim.sht = Some(sht);
        let mut asked = false;
        for _ in 0..(12.0 / TICK) as usize {
            go(&mut sim, &mut squad, TICK);
            let m = &squad.others[0].members[0];
            asked |= m.pursuit.is_some() || m.path_wait > 0.0;
        }
        assert!(!asked, "{ai:?}: he asked his grid for a way round");
        let at = lead(&sim, &squad.others[0]);
        assert!(at[1] > 80.0, "{ai:?}: he stayed below the ledge at {at:?}, {:?}", told(&squad));
    }
}

// The cautious regroup: a cautious leader who has walked 1600 stops at the point he is going to
// and waits for the men behind him to close up
fn cautious_walk(follower_at: Option<V3>) -> (Sim, Squad) {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[Step::Mode(RoeMode::SilentEngage), Step::Speed(RoeSpeed::Cautious), mv(-300.0, 250.0)]);
    sim.plan_execution = true;
    go(&mut sim, &mut squad, 0.5);
    if let Some(at) = follower_at {
        let f = squad.others[0].members[1].slot;
        sim.players[f].player.pos = at;
    }
    (sim, squad)
}

/// A leader who stands on his walk says in the log what for: here a man who does not come up
#[test]
fn a_leader_who_stands_on_his_walk_tells_the_log_whom_he_waits_for() {
    let (mut sim, mut squad) = cautious_walk(None);
    let (leader, f) = (squad.others[0].members[0].slot, squad.others[0].members[1].slot);
    let at = sim.players[leader].player.pos;
    squad.others[0].team.regroup = Some(Regroup { look_at: f32::MAX });
    for _ in 0..(6.0 / TICK) as usize {
        sim.players[f].player.pos = [at[0], at[1], at[2] - 260.0];
        go(&mut sim, &mut squad, TICK);
    }
    let said: Vec<String> = squad.events.iter().filter_map(|e| match e {
        AiEvent::Team { detail, .. } if detail.contains("the leader has stood") => Some(detail.clone()),
        _ => None,
    }).collect();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains(&format!("the team closes up: p{f} is too far behind")), "{said:?}");
}

// Held up by the men of another team just short of his point, he had been stuck so long that he no longer walked straight at it,
// and the route finder calls a point so near reached: he pressed no key any more
#[test]
fn a_leader_held_up_just_short_of_his_point_walks_the_last_steps_once_the_way_is_free() {
    let point = [36580.0, 32767.0, 33520.0];
    let Some((mut sim, mut squad)) = walks_on("cl10", [39761.0, 32767.0, 34052.0], [36577.8, 32767.0, 33499.7], &[point, [36380.0, 32767.0, 33380.0]]) else { return };
    let now = sim.time;
    let m = &mut squad.others[0].members[0];
    m.stuck = 7;
    m.no_direct_until = now + 3.0;
    go(&mut sim, &mut squad, 6.0);
    let l = squad.others[0].members[0].slot;
    assert!(told(&squad).iter().any(|(s, what)| s == "MoveTo" && *what == "done"), "he is at {:?}, stuck {}, {:?}", sim.players[l].player.pos, squad.others[0].members[0].stuck, told(&squad));
}

// A point with a wall between it and the next one: he goes round it by the level's file, and cuts the corner onto that way as onto
// any other. He walked up to the point itself, and the leaders of two teams with the same plan, neither of whom gives way to the
// other, kept each other off it for the rest of the mission
#[test]
fn a_leader_cuts_the_corner_onto_the_way_round_a_wall() {
    let (from, point, next) = ([36780.0, 32767.0, 33660.0], [36580.0, 32797.0, 33520.0], [36380.0, 32797.0, 33380.0]);
    let Some((mut sim, mut squad)) = walks_on("cl10", from, from, &[point, next]) else { return };
    assert_eq!(leg_way(&sim, plan_point(point), plan_point(next)), None, "the wall is there");
    let way = sim.sht.as_ref().and_then(|sht| crate::sim::area_path::find(sht, plan_point(point), plan_point(next)));
    assert!(way.is_some(), "and the file has a way round it");
    let (at, what) = first_leg_ends(&mut sim, &mut squad, 10.0).expect("the leg ends");
    assert_eq!(what, "done");
    assert!(flat(at, point) > LEG_NEAR, "he walked up to the point: {at:?}, the way {way:?}");
    go(&mut sim, &mut squad, 10.0);
    assert!(flat(lead(&sim, &squad.others[0]), next) <= LEG_NEAR + 1.0, "{:?}, {:?}", lead(&sim, &squad.others[0]), told(&squad));
}

#[test]
fn at_cautious_the_leader_regroups_at_the_point_after_1600_walked() {
    let (mut sim, mut squad) = cautious_walk(None);
    assert!(!squad.others[0].regrouping());
    squad.others[0].team.cautious_walked = CAUTIOUS_REGROUP - 5.0;
    go(&mut sim, &mut squad, 0.5);
    // Past 1600 the count freezes, and the step is not done: the regroup waits for the point
    assert!(squad.others[0].team.cautious_walked < 0.0, "{}", squad.others[0].team.cautious_walked);
    assert!(!squad.others[0].regrouping());
    // The follower is far behind: at the point the team waits, under the stacking words
    let leader = squad.others[0].members[0].slot;
    for _ in 0..(8.0 / TICK) as usize {
        let f = squad.others[0].members[1].slot;
        sim.players[f].player.pos = [2000.0, 0.0, 2000.0];
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if squad.others[0].regrouping() {
            break;
        }
    }
    assert!(squad.others[0].regrouping(), "{:?}", told(&squad));
    assert!(flat(sim.players[leader].player.pos, [-300.0, 0.0, 250.0]) <= 50.0, "{:?}", sim.players[leader].player.pos);
    let line = squad.others[0].line(&sim, None);
    assert_eq!(line.caption.map(|c| c.0), Some("TEAM_ACTION_STACKING"));
    assert!(!told(&squad).contains(&("MoveTo".to_string(), "done")), "{:?}", told(&squad));
}

#[test]
fn the_regroup_ends_when_every_follower_is_within_120() {
    let (mut sim, mut squad) = cautious_walk(None);
    squad.others[0].team.cautious_walked = CAUTIOUS_REGROUP + 1.0;
    let leader = squad.others[0].members[0].slot;
    let f = squad.others[0].members[1].slot;
    for _ in 0..(10.0 / TICK) as usize {
        sim.players[f].player.pos = [2000.0, 0.0, 2000.0];
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if squad.others[0].regrouping() {
            break;
        }
    }
    assert!(squad.others[0].regrouping());
    go(&mut sim, &mut squad, 0.5);
    assert!(squad.others[0].regrouping(), "a man far behind keeps the team waiting");
    // Each man against the one in front of him: 121 behind the leader (his spot is 120 aside) is not close enough, 120 is
    let at = sim.players[leader].player.pos;
    sim.players[leader].look.0 = crate::sim::quantize(0.0);
    squad.others[0].members[0].fol.way = None;
    squad.others[0].members[1].on_follow = true;
    let behind = |d: f32| [at[0], at[1], at[2] - d];
    sim.players[f].player.pos = behind(121.0);
    assert!(!squad.others[0].regroup_gathered(&sim, &[leader, f]));
    sim.players[f].player.pos = behind(120.0);
    assert!(squad.others[0].regroup_gathered(&sim, &[leader, f]));
    go(&mut sim, &mut squad, 0.1);
    assert!(!squad.others[0].regrouping());
    assert_eq!(squad.others[0].team.cautious_walked, 0.0);
    assert!(told(&squad).contains(&("MoveTo".to_string(), "done")), "{:?}", told(&squad));
}

// A hostage in the file walks behind the one in front of it, another hostage or a man, and has closed up when it is near that one,
// however far the man at the head of them is
#[test]
fn a_hostage_behind_another_hostage_does_not_keep_the_regroup_waiting() {
    let (mut sim, mut squad) = cautious_walk(None);
    let (leader, f) = (squad.others[0].members[0].slot, squad.others[0].members[1].slot);
    squad.others[0].members[1].on_follow = true;
    let at = sim.players[leader].player.pos;
    sim.players[f].player.pos = [at[0] + 10.0, at[1], at[2]];
    let on = |back: f32| [at[0], at[1], at[2] - back];
    sim.npcs = vec![crate::sim::squad::tests::blind_terrorist_at(on(110.0)), crate::sim::squad::tests::blind_terrorist_at(on(229.0))];
    sim.escort_two(leader, [at, on(110.0)]);
    assert!(squad.others[0].regroup_gathered(&sim, &[leader, f]), "each is near the one in front of it");
    sim.escort_two(leader, [at, on(60.0)]);
    assert!(!squad.others[0].regroup_gathered(&sim, &[leader, f]), "the second is 169 behind the first");
}

// A man who opens a sliding door from where its leaf moves steps back off it, and it opens
#[test]
fn on_bt07_a_man_in_a_sliding_doors_way_steps_back_and_it_opens() {
    let Some((mut sim, _)) = crate::sim::squad::tests::level("bt07") else { return };
    let map = crate::sim::squad::tests::map_file("bt07");
    let read = crate::map::read(std::path::Path::new(&map)).unwrap();
    sim.sht = Some(crate::sht::read_with_planes(std::path::Path::new(&map), &read).unwrap());
    sim.npcs.clear();
    sim.original_brain = true;
    sim.animated_doors = true;
    sim.plan_execution = true;
    let door = sim.doors.iter().position(|d| d.name == "12103_door01").expect("the door");
    let nav = Navigation::for_map(&sim, &map, None);
    let mut squad = Squad::new(Some(nav));
    squad.set_plan(0, &[], true);
    let mut t = squad.sibling();
    assert_eq!(t.raise_team(&mut sim, &[[34201.21, 32777.0, 43508.36]], 0.0).len(), 1);
    t.set_plan(1, &[Step::MoveTo { at: [34176.3, 32877.0, 43525.4], flag: 0 }, Step::MoveTo { at: [34600.0, 32877.0, 43523.0], flag: 0 }], false);
    squad.add_team(t);
    let l = squad.others[0].members[0].slot;
    go(&mut sim, &mut squad, TICK);
    sim.players[l].player.pos = [34201.21, 32767.0, 43508.36];
    sim.players[l].door_met = Some(door);
    let mut most = 0.0f32;
    for _ in 0..(12.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        most = most.max(sim.door_states[door].open);
    }
    assert!(most >= 1.0, "open {most}, {:?}, door at {:?}, he at {:?}", sim.door_states[door], sim.doors[door].center(0.0), sim.players[l].player.pos);
}

// A plan point over a ladder, whose way the level's own file gives: the leader takes the ladder that crosses it
#[test]
fn on_rm05_a_leader_climbs_the_ladder_on_the_levels_own_way() {
    let Some((mut sim, _)) = crate::sim::squad::tests::level("rm05") else { return };
    let map = crate::sim::squad::tests::map_file("rm05");
    sim.load_ladder_walls();
    sim.set_ladder_walls(true);
    sim.npcs.clear();
    sim.original_brain = true;
    sim.plan_execution = true;
    let nav = Navigation::for_map(&sim, &map, None);
    let mut squad = Squad::new(Some(nav));
    squad.set_plan(0, &[], true);
    let mut t = squad.sibling();
    assert_eq!(t.raise_team(&mut sim, &[[37823.9, 32487.0, 37487.2]], 0.0).len(), 1);
    t.set_plan(1, &[Step::MoveTo { at: [37920.6, 32797.0, 37501.2], flag: 1 }], false);
    squad.add_team(t);
    go(&mut sim, &mut squad, TICK);
    let l = squad.others[0].members[0].slot;
    let (goal, now) = ([37920.6, 32767.0, 37501.2], sim.time);
    squad.others[0].members[0].find_level_way(&sim, goal, now);
    assert!(squad.others[0].members[0].way.is_some());
    go(&mut sim, &mut squad, 3.0);
    assert!(sim.players[l].ladder.is_some() || sim.players[l].player.pos[1] > 32700.0, "he is at {:?}", sim.players[l].player.pos);
    go(&mut sim, &mut squad, 6.0);
    assert!(sim.players[l].player.pos[1] > 32700.0, "he is at {:?}", sim.players[l].player.pos);
}

fn walks_on_m05(at: V3, points: &[V3]) -> Option<(Sim, Squad)> {
    walks_on("m05", [33757.0, 33327.0, 36057.0], at, points)
}

/// A leader raised at `at` on level `name` with `points` as his plan; the player stands at `player`
fn walks_on(name: &str, player: V3, at: V3, points: &[V3]) -> Option<(Sim, Squad)> {
    let map = crate::sim::squad::tests::map_file(name);
    if !std::path::Path::new(&map).exists() {
        return None;
    }
    let setup = crate::net::proto::Setup { map: map.clone(), mission: None, respawn: false, ..crate::net::lab::demo_setup() };
    let mut sim = crate::net::setup::build_sim(&setup).unwrap();
    sim.load_ladder_walls();
    assert_eq!(sim.add_player(player), Some(HUMAN));
    sim.original_brain = true;
    sim.plan_execution = true;
    let nav = Navigation::for_map(&sim, &map, None);
    let mut squad = Squad::new(Some(nav));
    squad.set_plan(0, &[], true);
    let mut t = squad.sibling();
    assert_eq!(t.raise_team(&mut sim, &[at], 0.0).len(), 1);
    t.set_plan(1, &points.iter().map(|&at| Step::MoveTo { at, flag: 1 }).collect::<Vec<_>>(), false);
    squad.add_team(t);
    Some((sim, squad))
}

// The grid has no way out of the corner he is in, but the level's own file has one: his points stay, and he walks them
#[test]
fn on_m05_a_leader_takes_the_levels_way_where_the_grid_has_none() {
    let points = [[33977.0, 33347.0, 34477.0], [33977.0, 33347.0, 34357.0], [34125.0, 33347.0, 34367.9]];
    let Some((mut sim, mut squad)) = walks_on_m05([34062.0, 33317.0, 34462.0], &points) else { return };
    go(&mut sim, &mut squad, 12.0);
    let l = squad.others[0].members[0].slot;
    let done = told(&squad);
    assert!(done.iter().all(|(_, what)| *what != "skipped"), "{done:?}");
    assert!(sim.players[l].player.pos[2] < 34400.0, "he is at {:?}, {done:?}", sim.players[l].player.pos);
}

// A point with no way to it is dropped alone: the way to the next one is looked for afresh
#[test]
fn on_m05_a_point_with_no_way_does_not_take_the_next_ones_with_it() {
    let Some((mut sim, mut squad)) = walks_on_m05([33977.0, 33317.0, 34600.0], &[[33977.0, 33347.0, 34477.0], [33977.0, 33347.0, 34557.0]]) else { return };
    go(&mut sim, &mut squad, TICK);
    let now = sim.time;
    let m = &mut squad.others[0].members[0];
    (m.blocked_since, m.lost, m.path_wait) = (Some(now), true, now + 1.0);
    go(&mut sim, &mut squad, 6.0);
    let told: Vec<_> = told(&squad).into_iter().filter(|(step, _)| step == "MoveTo").map(|(_, what)| what).collect();
    assert_eq!(told, ["skipped", "done"]);
}

// The grid shows a way back out of the room of M06's third bomb, but a wall stops the body on it and the level's file has none: once he
// has been stuck there his points on the other side are dropped one after the other, and his plan comes to its end
#[test]
fn on_cl06_a_leader_walled_in_on_the_grids_way_drops_the_points_beyond() {
    let points = [[34301.4, 31537.2, 29892.5], [34361.6, 31537.2, 30006.8], [34345.4, 31537.2, 31003.5], [34401.4, 31537.2, 31117.2]];
    let Some((mut sim, mut squad)) = walks_on("cl06", [32314.0, 35556.0, 21693.0], [33557.0, 31447.0, 26119.0], &points) else { return };
    let l = squad.others[0].members[0].slot;
    go(&mut sim, &mut squad, 60.0);
    let told: Vec<_> = told(&squad).into_iter().filter(|(step, _)| step == "MoveTo").map(|(_, what)| what).collect();
    assert_eq!(told, ["skipped"; 4], "he is at {:?}", sim.players[l].player.pos);
}

// So near the end of a wall that he sees no path point of the level's file he steps on as he faces until he does: his points stay
#[test]
fn on_bt09_a_leader_by_a_corner_steps_off_it_and_keeps_his_points() {
    let points = [[31080.1, 32897.0, 29360.8], [31117.0, 32897.0, 29632.0]];
    let Some((mut sim, mut squad)) = walks_on("bt09", [31087.0, 32767.0, 28437.0], [31138.0, 32767.0, 28868.6], &points) else { return };
    let l = squad.others[0].members[0].slot;
    assert!(crate::sim::area_path::blind(sim.sht.as_ref().unwrap(), sim.players[l].player.pos));
    go(&mut sim, &mut squad, 12.0);
    let told: Vec<_> = told(&squad).into_iter().filter(|(step, _)| step == "MoveTo").map(|(_, what)| what).collect();
    assert_eq!(told, ["done", "done"], "he is at {:?}", sim.players[l].player.pos);
}

#[test]
fn a_follower_on_a_ladder_keeps_the_regroup_waiting() {
    let (mut sim, mut squad) = cautious_walk(None);
    let leader = squad.others[0].members[0].slot;
    let f = squad.others[0].members[1].slot;
    squad.others[0].members[1].on_follow = true;
    let at = sim.players[leader].player.pos;
    sim.players[f].player.pos = [at[0] + 10.0, at[1], at[2]];
    assert!(squad.others[0].regroup_gathered(&sim, &[leader, f]));
    sim.players[f].ladder = Some(crate::ladder::OnLadder { index: 0, phase: crate::ladder::Phase::On { y: 0.0 }, lateral: 0.0, going_up: true });
    assert!(!squad.others[0].regroup_gathered(&sim, &[leader, f]));
}

#[test]
fn normal_speed_never_regroups() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[Step::Speed(RoeSpeed::Normal), mv(-300.0, 250.0)]);
    sim.plan_execution = true;
    go(&mut sim, &mut squad, 3.0);
    assert_eq!(squad.others[0].team.cautious_walked, 0.0);
    squad.others[0].team.cautious_walked = CAUTIOUS_REGROUP + 1.0;
    go(&mut sim, &mut squad, 15.0);
    assert!(!squad.others[0].regrouping());
    assert!(told(&squad).contains(&("MoveTo".to_string(), "done")), "{:?}", told(&squad));
}

#[test]
fn the_speed_key_from_blitz_to_cautious_zeroes_the_count() {
    let (_, mut squad) = room(1);
    squad.team.cautious_walked = 900.0;
    assert_eq!(squad.cycle_speed(0.0, true), "Speed: BLITZ");
    assert_eq!(squad.team.cautious_walked, 900.0);
    assert_eq!(squad.cycle_speed(1.0, true), "Speed: CAUTIOUS");
    assert_eq!(squad.team.cautious_walked, 0.0);
}

#[test]
fn a_look_around_turns_neither_body_nor_view() {
    let (mut sim, mut squad) = cautious_walk(None);
    squad.others[0].team.cautious_walked = CAUTIOUS_REGROUP + 1.0;
    let leader = squad.others[0].members[0].slot;
    let f = squad.others[0].members[1].slot;
    for _ in 0..(10.0 / TICK) as usize {
        sim.players[f].player.pos = [2000.0, 0.0, 2000.0];
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if squad.others[0].regrouping() {
            break;
        }
    }
    assert!(squad.others[0].regrouping());
    go(&mut sim, &mut squad, 0.5);
    let look = sim.players[leader].look;
    let mut began = Vec::new();
    for _ in 0..(40.0 / TICK) as usize {
        sim.players[f].player.pos = [2000.0, 0.0, 2000.0];
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if let Some(t) = sim.players[leader].look_around && !began.contains(&t.to_bits()) {
            began.push(t.to_bits());
        }
        assert_eq!(sim.players[leader].look, look);
    }
    // The first within 2 s, then one every 3 to 15 s, each after the last has played out
    assert!(began.len() >= 3, "{began:?}");
    let times: Vec<f32> = began.iter().map(|b| f32::from_bits(*b)).collect();
    assert!(times.windows(2).all(|w| w[1] - w[0] >= 3.0), "{times:?}");
}

#[test]
fn with_the_rule_off_no_regroup() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[Step::Speed(RoeSpeed::Cautious), mv(-300.0, 250.0)]);
    sim.plan_execution = false;
    squad.others[0].team.cautious_walked = CAUTIOUS_REGROUP + 1.0;
    let f = squad.others[0].members[1].slot;
    for _ in 0..(20.0 / TICK) as usize {
        sim.players[f].player.pos = [2000.0, 0.0, 2000.0];
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        assert!(!squad.others[0].regrouping());
    }
    assert_eq!(squad.others[0].team.cautious_walked, CAUTIOUS_REGROUP + 1.0);
}

#[test]
fn a_watched_ai_led_team_regroups_the_same() {
    let (mut sim, mut squad) = cautious_walk(None);
    squad.observing = true;
    squad.others[0].team.cautious_walked = CAUTIOUS_REGROUP + 1.0;
    let f = squad.others[0].members[1].slot;
    for _ in 0..(10.0 / TICK) as usize {
        sim.players[f].player.pos = [2000.0, 0.0, 2000.0];
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if squad.others[0].regrouping() {
            break;
        }
    }
    assert!(squad.others[0].regrouping());
    let leader = squad.others[0].members[0].slot;
    assert!(sim.players[leader].ai_played);
}

// A man at his own spot beside the one in front is gathered though he is further than 120 from the leader: the regroup does not
// wait for him to walk on to a place his own follow step has no use for
#[test]
fn a_follower_within_120_of_his_spot_beside_the_leader_is_gathered() {
    let (mut sim, mut squad) = cautious_walk(None);
    let leader = squad.others[0].members[0].slot;
    let f = squad.others[0].members[1].slot;
    squad.others[0].members[1].on_follow = true;
    squad.others[0].members[0].fol.way = None;
    sim.players[leader].look.0 = crate::sim::quantize(0.0);
    let at = sim.players[leader].player.pos;
    let (spot, side) = follow::formation_spot(&sim, at, 0.0, 0, 2, 1, false, false);
    assert!(side != 1 && (flat(spot, at) - 120.0).abs() < 1.0, "{spot:?} {side}");
    // 100 on from the spot, away from the leader: 220 from him, 100 from the spot
    let away = [(spot[0] - at[0]) / 120.0, 0.0, (spot[2] - at[2]) / 120.0];
    let at_d = |d: f32| [spot[0] + away[0] * d, at[1], spot[2] + away[2] * d];
    sim.players[f].player.pos = at_d(120.0);
    assert!(squad.others[0].regroup_gathered(&sim, &[leader, f]));
    sim.players[f].player.pos = at_d(121.0);
    assert!(!squad.others[0].regroup_gathered(&sim, &[leader, f]));
    // A man who is not on the follow step is not gathered, wherever he is
    sim.players[f].player.pos = at_d(0.0);
    assert!(squad.others[0].regroup_gathered(&sim, &[leader, f]));
    squad.others[0].members[1].on_follow = false;
    assert!(!squad.others[0].regroup_gathered(&sim, &[leader, f]));
}

// The count: 1600 is not past, 1601 is; the height counts; a different man in front adds nothing
#[test]
fn the_cautious_count_freezes_past_1600_by_3d_distance_and_only_for_the_same_leader() {
    let t = |walked: f32| {
        let mut t = TeamState::default();
        t.speed = RoeSpeed::Cautious;
        t.cautious_walked = walked;
        assert!(!t.count_walk(0.0, 3, [0.0; 3]));
        t
    };
    let mut a = t(1500.0);
    assert!(!a.count_walk(TICK, 3, [0.0, 0.0, 100.0]));
    assert_eq!(a.cautious_walked, 1600.0);
    let mut b = t(1500.0);
    assert!(b.count_walk(TICK, 3, [0.0, 101.0, 0.0]));
    assert!(b.cautious_walked < 0.0);
    // The man in front fell: the next is not counted for the way his predecessor went
    let mut c = t(1500.0);
    assert!(!c.count_walk(TICK, 4, [0.0, 0.0, 200.0]));
    assert_eq!(c.cautious_walked, 1500.0);
}

// The tick the count freezes the leg does not move: the leader holds where he is, then goes on to the point
#[test]
fn the_tick_the_count_freezes_the_leader_stops_and_then_goes_on() {
    let (mut sim, mut squad) = cautious_walk(None);
    squad.others[0].team.cautious_walked = CAUTIOUS_REGROUP - 0.5;
    let mut froze = false;
    for _ in 0..(3.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if squad.others[0].team.cautious_walked < 0.0 {
            froze = true;
            assert!(matches!(squad.others[0].order, Order::Go { reached: true, .. }), "{:?}", squad.others[0].order);
            break;
        }
    }
    assert!(froze);
    go(&mut sim, &mut squad, 1.0);
    assert!(matches!(squad.others[0].order, Order::Go { reached: false, .. }), "{:?}", squad.others[0].order);
}

// With the count frozen the wait stands between this point and the next: the leader does not cut the corner or steer past it
#[test]
fn a_frozen_count_has_no_corner_to_cut_at_the_point() {
    let a = [-300.0, 0.0, 250.0];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[Step::Speed(RoeSpeed::Cautious), mv(a[0], a[2]), mv(a[0], 350.0)]);
    sim.plan_execution = true;
    go(&mut sim, &mut squad, 0.5);
    let leader = squad.others[0].members[0].slot;
    sim.players[leader].player.pos = [-300.0, 0.0, 150.0];
    squad.others[0].team.cautious_walked = f32::MIN;
    go(&mut sim, &mut squad, 2.0 * TICK);
    let Order::Go { point, .. } = squad.others[0].order else { panic!("{:?}", squad.others[0].order) };
    assert!(flat(point, a) < 1.0, "steers at {point:?}");
    assert!(!told(&squad).contains(&("MoveTo".to_string(), "done")), "{:?}", told(&squad));
}

// The player's own cautious walk counts and regroups as the AI's does: the team waits for the man behind him at the point
#[test]
fn the_players_own_cautious_walk_regroups_at_the_point_too() {
    let (mut sim, mut squad) = room(1);
    sim.plan_execution = true;
    squad.set_plan(0, &[Step::Speed(RoeSpeed::Cautious), mv(500.0, 0.0)], true);
    squad.team.cautious_walked = CAUTIOUS_REGROUP - 50.0;
    let y = sim.players[HUMAN].player.pos[1];
    let m = squad.members[0].slot;
    let tick = |sim: &mut Sim, squad: &mut Squad, at: [f32; 3], pin: Option<V3>| {
        sim.players[HUMAN].player.pos = at;
        if let Some(p) = pin {
            sim.players[m].player.pos = p;
        }
        let input = stand(sim);
        squad.tick(sim, HUMAN, input);
    };
    let far = Some([-300.0, y, -300.0]);
    tick(&mut sim, &mut squad, [0.0, y, 0.0], far);
    tick(&mut sim, &mut squad, [0.0, y, 0.0], far);
    tick(&mut sim, &mut squad, [100.0, y, 0.0], far);
    assert!(squad.team.cautious_walked < 0.0, "{}", squad.team.cautious_walked);
    tick(&mut sim, &mut squad, [200.0, y, 0.0], far);
    assert!(squad.regrouping(), "the player's point passed without the regroup");
    assert_eq!(squad.team.queue.len(), 1);
    // The man closes up: the point is passed and the count starts again
    tick(&mut sim, &mut squad, [200.0, y, 0.0], Some([200.0, y, -60.0]));
    tick(&mut sim, &mut squad, [200.0, y, 0.0], None);
    assert!(!squad.regrouping());
    assert!(squad.team.queue.is_empty());
    assert_eq!(squad.team.cautious_walked, 0.0);
}

// A regroup goes with the point it waits at: a point skipped, a plan paused for the player's takeover, or the rule turned off
// leaves no stale wait
#[test]
fn the_regroup_goes_with_the_point_skipped_paused_or_the_rule_off() {
    let (_, mut squad) = cautious_walk(None);
    let wait = || Some(Regroup { look_at: 0.0 });
    squad.others[0].team.regroup = wait();
    squad.others[0].team.skip_point();
    assert!(!squad.others[0].regrouping());
    squad.others[0].team.regroup = wait();
    squad.others[0].pause_plan();
    assert!(!squad.others[0].regrouping());
    let (mut sim, mut squad) = cautious_walk(None);
    squad.others[0].team.regroup = wait();
    sim.plan_execution = false;
    go(&mut sim, &mut squad, 0.5);
    assert!(!squad.others[0].regrouping());
}

// A press of the use key works no object behind a wall: near enough to one on the wall's other side, a man goes on round to it
#[test]
fn an_object_behind_a_wall_is_worked_from_the_room_it_is_in() {
    let Some((mut sim, _)) = crate::sim::squad::tests::level("rm06") else { return };
    let map = crate::sim::squad::tests::map_file("rm06");
    let read = crate::map::read(std::path::Path::new(&map)).unwrap();
    sim.sht = Some(crate::sht::read_with_planes(std::path::Path::new(&map), &read).unwrap());
    sim.npcs.clear();
    sim.rules = None;
    sim.plan_execution = true;
    sim.mission_objects = true;
    let start = [34718.0, 32767.0, 30997.0];
    let mut phone = keyboard([34820.7, 32901.0, 31055.1]);
    phone.name = "Phone".into();
    sim.gadgets.objects = vec![phone];
    sim.players[HUMAN].player = Player::new(start);
    let nav = Navigation::for_squad_from(&sim, "data/map/rm06/rm06.map", &[start]);
    let mut squad = Squad::new(Some(nav));
    let near = [[start[0], start[1], start[2] - 90.0]];
    assert_eq!(squad.enlist_at(&mut sim, HUMAN, &near, 1).len(), 1);
    squad.place_team(&mut sim, HUMAN);
    squad.set_plan(0, &[Step::ManipulateObject { name: "Phone".into() }], true);
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    let eye = sim.eye(HUMAN);
    assert!(dist3(eye, sim.gadgets.objects[0].pos) < crate::sim::gadgets::OBJECT_USE_REACH, "he starts within reach, the wall between: {eye:?}");
    go(&mut sim, &mut squad, 60.0);
    assert!(sim.gadgets.objects[0].done, "he stands at {:?}", sim.players[HUMAN].player.pos);
}

/// A team of `n` by the original's rules on `steps`, a terrorist who never falls 700 before the leader, and a place to hide
/// from him behind them; the leader's gun is empty
fn leader_run_dry(n: usize, steps: &[Step]) -> (Sim, Squad, usize, V3) {
    let (mut sim, mut squad) = two_teams(0, n, (-300.0, -200.0), steps);
    (sim.original_brain, sim.plan_execution) = (true, true);
    let hide = [100.0, 0.0, -350.0];
    let mut sht = strips(vec![]);
    let area = &mut sht.rooms[0].areas[0];
    // It covers whoever is to the +z of it
    area.cover = vec![crate::sht::CoverPoint { at: hide, d1: [-1.0, 0.1], d2: [1.0, 0.1], crouch: true }];
    area.grid.cover = vec![vec![0]];
    sim.sht = Some(sht);
    let foe = [-300.0, 0.0, 400.0];
    assert!(crate::sim::original_ai::in_cover_arc(&sim.sht.as_ref().unwrap().rooms[0].areas[0].cover[0], foe));
    sim.npcs.push(blind_terrorist_at(foe));
    let l = squad.others[0].members[0].slot;
    sim.players[l].ammo = 0;
    assert!(sim.players[l].reserve > 0);
    (sim, squad, l, hide)
}

// With an empty gun in a fight a man leaves it, runs to the nearest place that covers him from the one he fought, crouches
// there and reloads; then he fights on
#[test]
fn a_man_whose_gun_runs_empty_in_a_fight_reloads_in_cover_and_fights_on() {
    let (mut sim, mut squad, l, hide) = leader_run_dry(1, &[Step::WaitFor { code: 1 }]);
    let (mut nearest, mut low, mut shots) = (f32::INFINITY, false, 0);
    for _ in 0..(12.0 / TICK) as usize {
        shots += go(&mut sim, &mut squad, TICK).iter().filter(|e| matches!(e, Event::Shot { player, .. } if *player == l)).count();
        let p = &sim.players[l];
        nearest = nearest.min(flat(p.player.pos, hide));
        low |= flat(p.player.pos, hide) <= 41.0 && p.player.crouched;
    }
    assert!(nearest <= 41.0, "he came within {nearest} of the place");
    assert!(low, "he crouched there");
    assert!(shots > 0, "and he fires again");
}

// Two men do not hide at one place
#[test]
fn a_man_with_an_empty_gun_does_not_run_to_a_place_another_holds() {
    let (mut sim, mut squad, l, hide) = leader_run_dry(2, &[Step::WaitFor { code: 1 }]);
    let f = squad.others[0].members[1].slot;
    sim.players[f].ammo = 0;
    // Both are in the fight already
    let foe = [-300.0, 120.0, 400.0];
    for m in &mut squad.others[0].members {
        m.target = Some(crate::sim::squad::Held { npc: 0, aim: foe, seen_at: sim.time });
        m.gunner.face_now(yaw_of(sub(foe, sim.eye(m.slot))), 0.0);
    }
    go(&mut sim, &mut squad, TICK);
    let place = |s: usize| sim.players[s].cover_held;
    assert!(place(l).is_some(), "the first goes to {hide:?}");
    assert_eq!(place(f), None, "the second stays where he is");
}

// A leader who hides to reload drops no point of his plan meanwhile, and goes on with it once the fight is over
#[test]
fn a_leader_who_hides_to_reload_keeps_his_plans_point() {
    let (mut sim, mut squad, l, hide) = leader_run_dry(1, &[mv(-300.0, 250.0)]);
    let mut hid = false;
    for _ in 0..(8.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        hid |= flat(sim.players[l].player.pos, hide) <= 41.0;
        if hid && sim.players[l].ammo > 0 {
            break;
        }
    }
    assert!(hid && told(&squad).is_empty(), "{hid} {:?}", told(&squad));
    sim.npcs.clear();
    go(&mut sim, &mut squad, 10.0);
    assert_eq!(told(&squad), [("MoveTo".to_string(), "done")], "he stands at {:?}", lead(&sim, &squad.others[0]));
}

/// A man 60 off a wall with a doorway 100 wide in it at z = 100, `x` along from the doorway's middle, and what else stands there
fn at_a_doorway(x: f32, more: &[(V3, V3)]) -> (Sim, Doorway) {
    let (mut sim, _) = room(0);
    sim.blast_rules = true;
    let mut boxes = vec![([-900.0, 0.0, 90.0], [-50.0, 400.0, 110.0]), ([50.0, 0.0, 90.0], [900.0, 400.0, 110.0])];
    boxes.extend_from_slice(more);
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &boxes);
    sim.players[HUMAN].player.pos = [x, 0.0, 40.0];
    (sim, Doorway::new([0.0, 0.0, 100.0], [1.0, 0.0, 0.0], 100.0).unwrap().toward([0.0, 0.0, 0.0]))
}

#[test]
fn a_throw_that_strikes_a_side_wall_deep_in_the_room_has_not_struck_the_opening() {
    let pillar = [([30.0, 0.0, 500.0], [60.0, 400.0, 900.0])];
    let (sim, d) = at_a_doorway(0.0, &pillar);
    let eye = sim.eye_at([0.0, 0.0, 40.0], false, None, 0);
    let way = [3.5, 0.0, 60.0];
    let hit = sim.world.grenade_hit(eye, way.map(|v| v / length(way)), 3000.0).expect("the pillar");
    assert!(hit.normal[0].abs() > 0.5 && hit.dist > 400.0, "{hit:?}");
    assert!(!strikes_the_opening(&sim, &d, eye, [3.5, eye[1], 100.0], false, Grenade::Flashbang), "the pillar 400 past the doorway");
    // The jamb itself still counts
    assert!(strikes_the_opening(&sim, &d, eye, [49.0, eye[1], 100.0], false, Grenade::Flashbang), "the jamb");
}

#[test]
fn a_leaned_throw_is_aimed_and_checked_from_where_the_eye_really_is() {
    let mut leaned = 0;
    for x in (200..=400).step_by(10).flat_map(|x| [x as f32, -(x as f32)]) {
        let (sim, d) = at_a_doorway(x, &[]);
        let aim = throw_aim(&sim, &d, HUMAN, Grenade::FragGrenade, false);
        let from = thrown_from(&sim, HUMAN, &aim);
        if aim.lean == 0 {
            assert_eq!(from, sim.eye(HUMAN));
            continue;
        }
        leaned += 1;
        // The way he faces from that eye goes through the point he aims at
        let f = crate::net::bot::horizontal(aim.yaw);
        let to = sub(aim.at, from);
        assert!((f[0] * to[2] - f[2] * to[0]).abs() < 0.5, "{x}: {aim:?} from {from:?}");
    }
    assert!(leaned > 0);
}

#[test]
fn no_one_leans_to_throw_into_a_wall_beside_him() {
    let mut blocked = 0;
    for x in (200..=400).step_by(10).map(|x| x as f32) {
        let (sim, d) = at_a_doorway(x, &[]);
        if throw_aim(&sim, &d, HUMAN, Grenade::FragGrenade, false).lean == 0 {
            continue;
        }
        // A post between him and the doorway, against his shoulder and lower than his eye's line
        let edge = x - 36.0;
        let (sim, d) = at_a_doorway(x, &[([edge - 8.0, 0.0, 0.0], [edge, 120.0, 85.0])]);
        assert_eq!(throw_aim(&sim, &d, HUMAN, Grenade::FragGrenade, false).lean, 0, "{x}");
        blocked += 1;
    }
    assert!(blocked > 0);
}

// Waits that had no end

#[test]
fn a_thrower_cut_off_from_its_spot_does_not_hold_the_team_for_ever() {
    let at = [0.0, 0.0, 60.0];
    let (mut sim, mut squad) = two_teams(0, 2, (-200.0, -250.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at }, mv(-300.0, 0.0)]);
    add_wide_door(&mut sim, 100.0);
    let thrower = squad.others[0].members[1].slot;
    carry(&mut sim, thrower, GrenadeDef::flashbang(), 1);
    for _ in 0..(40.0 / TICK) as usize {
        // Held far from the stack
        sim.players[thrower].player.pos = [-400.0, 0.0, -400.0];
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
    }
    assert!(detail_of(&squad, "skipped").iter().any(|d| d.contains("could not get back to its spot")), "{:?} {:?}", told(&squad), squad.others[0].team.current());
}

// An elite team's: the stock team's order is refused at once (`grenade_order`)
#[test]
fn an_automatic_door_no_one_opens_gives_the_grenade_step_up() {
    let at = [0.0, 0.0, 60.0];
    let (mut sim, mut squad) = two_teams(0, 1, (-200.0, -250.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at }, mv(-300.0, 0.0)]);
    add_wide_door(&mut sim, 100.0);
    sim.auto_doors = true;
    sim.doors[0].auto = true;
    squad.set_ai(RainbowAi::Elite, 7);
    carry(&mut sim, squad.others[0].members[0].slot, GrenadeDef::flashbang(), 1);
    go(&mut sim, &mut squad, 40.0);
    assert!(detail_of(&squad, "skipped").iter().any(|d| d.contains("the door stayed shut")), "{:?} {:?}", told(&squad), squad.others[0].team.current());
    assert!(flat(lead(&sim, &squad.others[0]), [-300.0, 0.0, 0.0]) < 150.0, "and the plan went on");
}

/// A plan leg to the far side of the wide door whose leader is at it, having run into it: the box is one room, so the meeting
/// is given
fn leader_at_a_door(mates: usize) -> (Sim, Squad) {
    // As a plan is walked in a game
    let (mut sim, mut squad) = two_teams(0, mates, (0.0, 30.0), &[mv(0.0, 300.0)]);
    add_wide_door(&mut sim, 100.0);
    (sim.plan_execution, sim.free_doors) = (true, true);
    go(&mut sim, &mut squad, TICK);
    squad.others[0].team.cur.as_mut().expect("on the leg").leg_door = Some(LegDoor { door: 0, gathered: false, since: 0.0, look_at: 0.0, shot: false });
    (sim, squad)
}

#[test]
fn a_locked_door_on_the_leaders_way_is_shot_open_at_assault_and_blitz() {
    let Some(shotgun) = kit_gun("pw_shotgun.wpn") else { return };
    let (mut sim, mut squad) = leader_at_a_door(2);
    (sim.door_destroyed, sim.locked_doors) = (false, true);
    sim.gadgets.locked.push(0);
    let t = &mut squad.others[0];
    (t.team.mode, t.team.speed) = (RoeMode::Engage, RoeSpeed::Blitz);
    let mate = t.members[1].slot;
    sim.arm(mate, &[(shotgun, 3)]);
    sim.players[mate].demolitions = 90.0;
    go(&mut sim, &mut squad, 20.0);
    assert!(!shut(&sim) && !sim.gadgets.locked.contains(&0), "{:?} {:?}", told(&squad), detail_of(&squad, "info"));
    assert!(says(&squad, "info", &format!("slot {mate} shoots the lock")), "{:?}", detail_of(&squad, "info"));
}

#[test]
fn a_locked_door_a_step_opens_is_shot_open_at_assault_and_blitz() {
    let Some(shotgun) = kit_gun("pw_shotgun.wpn") else { return };
    let (mut sim, mut squad) = two_teams(0, 2, (-100.0, -100.0), &[Step::ManipulateObject { name: "door".into() }]);
    add_wide_door(&mut sim, 100.0);
    (sim.door_destroyed, sim.locked_doors) = (false, true);
    sim.gadgets.locked.push(0);
    let t = &mut squad.others[0];
    (t.team.mode, t.team.speed) = (RoeMode::Engage, RoeSpeed::Blitz);
    let mate = t.members[1].slot;
    sim.arm(mate, &[(shotgun, 3)]);
    sim.players[mate].demolitions = 90.0;
    go(&mut sim, &mut squad, 30.0);
    assert!(!shut(&sim) && !sim.gadgets.locked.contains(&0), "{:?} {:?}", told(&squad), detail_of(&squad, "info"));
    assert!(says(&squad, "info", &format!("slot {mate} shoots the lock")), "{:?}", detail_of(&squad, "info"));
}

#[test]
fn a_leader_whose_door_is_left_at_a_crack_opens_it_again() {
    let (mut sim, mut squad) = leader_at_a_door(1);
    let mut cracked = false;
    let mut opened = false;
    for _ in 0..(15.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        // Another team leaves it at a crack as he starts on it
        if !cracked && sim.door_states[0].opening {
            sim.door_states[0] = crate::door::DoorState { open: 0.1, opening: true, aim: Some(0.1), ..Default::default() };
            sim.world.set_door_open(0, 0.1);
            cracked = true;
        }
        opened |= cracked && sim.door_states[0].open >= 1.0;
    }
    assert!(cracked, "he pressed it: {:?} {:?} {:?}", told(&squad), detail_of(&squad, "done"), lead(&sim, &squad.others[0]));
    assert!(opened, "{:?} {:?}", sim.door_states[0], told(&squad));
}

#[test]
fn a_leg_door_that_does_not_open_is_not_waited_at_for_ever() {
    let (mut sim, mut squad) = leader_at_a_door(1);
    sim.auto_doors = true;
    sim.doors[0].auto = true;
    go(&mut sim, &mut squad, 30.0);
    assert!(detail_of(&squad, "skipped").iter().any(|d| d.contains("did not open in")), "{:?}", told(&squad));
}

#[test]
fn a_breach_goes_to_the_leaf_that_is_left_and_is_done_when_none_is() {
    for gone in [1usize, 2] {
        let (mut sim, mut squad) = two_teams(0, 1, (0.0, -200.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }]);
        add_wide_door(&mut sim, 100.0);
        add_wide_door(&mut sim, 110.0);
        leaves_in_world(&mut sim, &[100.0, 110.0]);
        arm_team(&mut sim, &squad.others[0]);
        go(&mut sim, &mut squad, TICK);
        squad.others[0].team.cur.as_mut().expect("at the step").doors = vec![0, 1];
        for i in 0..gone {
            sim.set_door_gone(i, true);
        }
        go(&mut sim, &mut squad, 20.0);
        if gone == 1 {
            assert!(detail_of(&squad, "info").iter().any(|d| d.contains("set the charge on door")), "{:?} {:?}", told(&squad), detail_of(&squad, "skipped"));
            assert!(told(&squad).contains(&("BreachDoor".to_string(), "done")), "{:?}", detail_of(&squad, "skipped"));
        } else {
            assert!(detail_of(&squad, "done").iter().any(|d| d.contains("already open")), "{:?}", told(&squad));
        }
    }
}

/// A breach on Alpha, run until the carrier has set the charge and gone back
fn charge_set() -> (Sim, Squad, usize) {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: 0 }, mv(-300.0, -200.0)]);
    add_wide_door(&mut sim, 100.0);
    (sim.blast_rules, sim.door_destroyed, sim.god) = (true, true, false);
    sim.door_breaking = vec![crate::door::Breaking::default()];
    leaves_in_world(&mut sim, &[100.0]);
    arm_team(&mut sim, &squad.others[0]);
    let carrier = squad.others[0].members[0].slot;
    go(&mut sim, &mut squad, 16.0);
    assert_eq!(sim.gadgets.placed.len(), 1, "{:?}", told(&squad));
    (sim, squad, carrier)
}

#[test]
fn a_carrier_back_at_his_charge_gets_clear_again_before_he_sets_it_off() {
    if crate::test_data_missing() {
        return;
    }
    let (mut sim, mut squad, carrier) = charge_set();
    // Beside it again when the code comes
    let charge = sim.gadgets.placed[0].pos;
    sim.players[carrier].player.pos = [charge[0], 0.0, charge[2] - 50.0];
    squad.give_go_code(&sim, 0);
    let mut from = None;
    for _ in 0..(30.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if from.is_none() && sim.gadgets.placed.is_empty() {
            from = Some(flat(sim.players[carrier].player.pos, charge));
        }
    }
    let from = from.unwrap_or_else(|| panic!("it was set off: {:?} {:?}", told(&squad), detail_of(&squad, "skipped")));
    assert!(from > 100.0, "clear of it first: {from}");
    assert_eq!(sim.players[carrier].hp, crate::sim::PLAYER_HP);
}

#[test]
fn a_charge_no_one_can_get_clear_of_is_not_set_off() {
    if crate::test_data_missing() {
        return;
    }
    let (mut sim, mut squad, carrier) = charge_set();
    // A charge whose blast fills the box
    for e in sim.ecm.explosions.iter_mut().filter(|e| e.name.eq_ignore_ascii_case("Breaching Charge")) {
        e.blast_radius = 1000.0;
        e.back = None;
        (e.zone.kill_range, e.zone.stun_range) = (1000.0, 1000.0);
    }
    squad.give_go_code(&sim, 0);
    go(&mut sim, &mut squad, 10.0);
    assert!(detail_of(&squad, "skipped").iter().any(|d| d.contains("the charge is not set off")), "{:?} {:?}", told(&squad), detail_of(&squad, "info"));
    assert_eq!(sim.gadgets.placed.len(), 1, "it still sits on the door");
    assert_eq!(sim.players[carrier].hp, crate::sim::PLAYER_HP);
}

#[test]
fn the_frags_predicted_bursts_are_where_the_thrown_one_goes_off() {
    let (mut sim, squad) = two_teams(0, 1, (-200.0, -300.0), &[]);
    sim.blast_rules = true;
    let slot = squad.others[0].members[0].slot;
    let eye = sim.eye(slot);
    let at = [eye[0], eye[1], eye[2] + 100.0];
    let bursts = frag_bursts(&sim, slot, eye, at, room::THROW_POWER);
    assert_eq!(bursts.len(), 5);
    let thrown = crate::sim::lob::flight_original(&sim.world, eye, [0.0, 0.0, 1.0], room::THROW_POWER, crate::grenade::original_fuse_of(None), false).0;
    assert_eq!(bursts[0], thrown);
}

#[test]
fn a_frag_that_would_burst_by_a_man_of_ours_is_seen_to() {
    let (mut sim, squad) = two_teams(0, 1, (-200.0, -300.0), &[]);
    (sim.blast_rules, sim.god) = (true, false);
    let slot = squad.others[0].members[0].slot;
    let eye = sim.eye(slot);
    let at = [eye[0], eye[1], eye[2] + 100.0];
    let burst = frag_bursts(&sim, slot, eye, at, room::THROW_POWER)[0];
    // Far from every burst no one is hurt; standing by one he is
    for man in [slot, HUMAN] {
        sim.players[man].player.pos = [burst[0], 0.0, burst[2] - 5000.0];
    }
    assert_eq!(frag_would_hurt(&sim, slot, eye, at, sim.players[slot].player.pos), None);
    sim.players[HUMAN].player.pos = [burst[0], 0.0, burst[2]];
    assert_eq!(frag_would_hurt(&sim, slot, eye, at, sim.players[slot].player.pos).map(|h| h.0), Some(HUMAN));
}

// Under the fragments rule a frag hurts to 5 m: a mate 8 m from where it bursts is no reason to hold it, one 4 m off is
#[test]
fn a_frag_is_thrown_with_a_mate_8_m_from_its_burst_and_held_with_one_4_m_off() {
    let (mut sim, squad) = two_teams(0, 1, (-200.0, -300.0), &[]);
    (sim.blast_rules, sim.god) = (true, false);
    (sim.modern_handling, sim.real_frags, sim.frag_fragments) = (true, true, true);
    // Open floor, so that no wall of the room answers for the reach
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 6000.0, &[]);
    let slot = squad.others[0].members[0].slot;
    let eye = sim.eye(slot);
    let at = [eye[0], eye[1], eye[2] + 100.0];
    let burst = frag_bursts(&sim, slot, eye, at, room::THROW_POWER)[0];
    // The thrower is out of it: only the mate is judged
    sim.players[slot].player.pos = [burst[0], 0.0, burst[2] - 5000.0];
    for (off, held) in [(850.0, false), (400.0, true)] {
        sim.players[HUMAN].player.pos = [burst[0] + off, 0.0, burst[2]];
        assert_eq!(frag_would_hurt(&sim, slot, eye, at, sim.players[slot].player.pos).map(|h| h.0), held.then_some(HUMAN), "{off}");
    }
    // By the table of older recordings the mate 8 m off does hold it
    sim.frag_fragments = false;
    sim.players[HUMAN].player.pos = [burst[0] + 850.0, 0.0, burst[2]];
    assert_eq!(frag_would_hurt(&sim, slot, eye, at, sim.players[slot].player.pos).map(|h| h.0), Some(HUMAN));
}

// A Snipe's hand-out gathers its men by their step and where they stand: a fight holds nobody back, a ladder does
#[test]
fn a_snipe_is_handed_out_with_a_man_in_a_fight_but_not_with_one_on_a_ladder() {
    let at = [-200.0, 0.0, 100.0];
    let step = Step::Snipe { at, target: [300.0, 0.0, 100.0], code: 1 };
    for ladder in [false, true] {
        let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), std::slice::from_ref(&step));
        sim.plan_execution = true;
        let (l, f) = (squad.others[0].members[0].slot, squad.others[0].members[1].slot);
        sim.players[l].player.pos = at;
        sim.players[f].player.pos = [at[0], 0.0, at[2] - 100.0];
        let t = &mut squad.others[0];
        t.members[1].on_follow = true;
        (t.members[1].may_fight, t.members[1].target) = (true, Some(super::super::Held { npc: 0, aim: [0.0; 3], seen_at: sim.time }));
        if ladder {
            sim.players[f].ladder = Some(crate::ladder::OnLadder { index: 0, phase: crate::ladder::Phase::On { y: 0.0 }, lateral: 0.0, going_up: true });
        }
        sim.players[f].ai_played = true;
        let mut r = Running::new(Queued { step: step.clone(), order: false, search: false }, sim.time);
        t.hand_out_snipe(&sim, &[l, f], &mut r, at, [300.0, 0.0, 100.0]);
        assert_eq!(r.handed, !ladder, "ladder {ladder}");
    }
}

// The code come, the men drop their Snipe steps that tick, a fight or not, on an AI team and on the player's
#[test]
fn a_snipes_men_drop_their_places_the_tick_its_code_comes() {
    let step = Step::Snipe { at: [-200.0, 0.0, 100.0], target: [300.0, 0.0, 100.0], code: 1 };
    for player in [true, false] {
        let (mut sim, mut squad) = if player {
            players_post(2, step.clone(), false)
        } else {
            let (mut sim, squad) = two_teams(0, 2, (-300.0, -200.0), std::slice::from_ref(&step));
            sim.plan_execution = true;
            (sim, squad)
        };
        go(&mut sim, &mut squad, 10.0);
        if !player {
            close_up(&mut sim, &squad);
        }
        go(&mut sim, &mut squad, 10.0);
        let t = if player { &mut squad } else { &mut squad.others[0] };
        assert!(t.team.snipe().is_some(), "player {player}: the list");
        let m = t.members.last_mut().unwrap();
        (m.may_fight, m.target) = (true, Some(super::super::Held { npc: 0, aim: [0.0; 3], seen_at: sim.time }));
        squad.go_codes[1] = sim.time;
        squad.others.iter_mut().for_each(|t| t.go_codes[1] = sim.time);
        go(&mut sim, &mut squad, TICK);
        let t = if player { &squad } else { &squad.others[0] };
        assert!(t.team.snipe().is_none(), "player {player}: the list is still held");
    }
}

// Its code come, a Snipe that was never handed out hands out nothing
#[test]
fn a_snipe_hands_nothing_out_once_its_code_came() {
    let at = [-200.0, 0.0, 100.0];
    let step = Step::Snipe { at, target: [300.0, 0.0, 100.0], code: 1 };
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), std::slice::from_ref(&step));
    sim.plan_execution = true;
    let (l, f) = (squad.others[0].members[0].slot, squad.others[0].members[1].slot);
    sim.players[l].player.pos = at;
    sim.players[f].player.pos = [at[0], 0.0, at[2] - 100.0];
    let t = &mut squad.others[0];
    t.members[1].on_follow = true;
    let mut r = Running::new(Queued { step: step.clone(), order: false, search: false }, sim.time);
    r.came = Some(sim.time);
    t.man_post(&mut sim, &[l, f], &mut r, at, Some([300.0, 0.0, 100.0]));
    assert!(!r.handed && r.snipe.is_none());
}

// On the player's team, as on an AI team, the man whose spot is taken up stays where he is while the others hold the post
#[test]
fn a_man_of_the_players_team_whose_spot_is_blocked_stays_where_he_is() {
    let at = [-200.0, 0.0, 100.0];
    for step in [Step::Cover { at, watch: [300.0, 0.0, 100.0], code: 0 }, Step::Defend { at, code: 0 }] {
        let (mut sim, mut squad) = players_post(2, step.clone(), false);
        sim.players[HUMAN].look.0 = crate::sim::quantize(-90.0);
        let (want, _) = post_spot(at, [1.0, 0.0], 0, 2, matches!(step, Step::Defend { .. }), false);
        sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([want[0] - 20.0, 0.0, want[1] - 20.0], [want[0] + 20.0, 200.0, want[1] + 20.0])]);
        go(&mut sim, &mut squad, 12.0);
        let spots = squad.team.at_post.as_ref().expect("at the post").spots.clone();
        assert_eq!(spots.len(), 1, "{step:?}: {spots:?}");
        let blocked = squad.members.iter().map(|m| m.slot).find(|&s| s != spots[0].slot).unwrap();
        let stood = sim.players[blocked].player.pos;
        // The player walks off and leaves the post behind him
        for _ in 0..(6.0 / TICK) as usize {
            let input = crate::sim::squad::tests::walk_to(&sim, [400.0, 0.0, -400.0]);
            squad.tick(&mut sim, HUMAN, input);
        }
        assert!(flat(sim.players[HUMAN].player.pos, at) > 300.0, "the player did not get away: {:?}", sim.players[HUMAN].player.pos);
        let now = sim.players[blocked].player.pos;
        assert!(flat(now, stood) < 60.0, "{step:?}: from {stood:?} to {now:?}");
    }
}

// Held, a man on his spot goes on looking: at a post of the plan on an AI team, and at one a team order gave, on the
// player's team and on one the AI leads
#[test]
fn held_a_man_on_his_spot_at_any_post_goes_on_looking() {
    let step = Step::Cover { at: [-200.0, 0.0, 100.0], watch: [300.0, 0.0, 100.0], code: 1 };
    let timers = |t: &Squad| t.team.cur.as_ref().expect("at the post").looks.clone();
    // An AI team at its plan's post
    let (mut sim, mut squad) = at_a_post(false, 1, &step);
    assert!(squad.hold_team(1, true));
    let before = timers(&squad.others[0]);
    go(&mut sim, &mut squad, 1.0);
    assert_ne!(timers(&squad.others[0]), before, "the plan's post, held");
    // A post by a team order
    for command in [Command::TeamCover, Command::TeamDefend] {
        let (mut sim, mut squad) = room(2);
        squad.set_plan(0, &[], true);
        squad.command_aimed(&mut sim, HUMAN, command, Some(floor_ahead()), None);
        go(&mut sim, &mut squad, 12.0);
        assert!(!timers(&squad).is_empty(), "{command:?}: nobody looks at an order's post");
        let spots = squad.spots.len();
        squad.order = Order::Hold;
        let before = timers(&squad);
        go(&mut sim, &mut squad, 1.0);
        assert_ne!(timers(&squad), before, "{command:?}: held");
        assert!(squad.spots.len() <= spots.max(1), "{command:?}: {:?}", squad.spots.len());
    }
}

/// Meeting points, times and quiet (`waits`)
mod holds;
mod spot;
mod way;
mod from_here;
mod orders;

// An elite team's flashbang goes through the doorway or is not thrown (the owner's round: three of nine never went in)

/// A doorway as `at_a_doorway` with the thrower `x` along it, in an elite team's rules
fn flash_scene(x: f32, more: &[(V3, V3)]) -> (Sim, Doorway) {
    let (mut sim, d) = at_a_doorway(x, more);
    sim.players[HUMAN].grenades_skill = 1.0;
    (sim, d)
}

#[test]
fn a_flashbang_that_strikes_something_before_the_doorway_does_not_go_in() {
    let (sim, d) = flash_scene(0.0, &[]);
    let eye = sim.eye(HUMAN);
    let at = [0.0, eye[1], 100.0];
    assert!(throw_goes_in(&sim, &d, HUMAN, eye, at, Grenade::Flashbang, room::THROW_POWER), "the open doorway");
    // A block across the doorway: the flight comes back, and the straight frame test is not what decides
    let (sim, d) = flash_scene(0.0, &[([-50.0, 0.0, 85.0], [50.0, 400.0, 90.0])]);
    assert!(!throw_goes_in(&sim, &d, HUMAN, eye, at, Grenade::Flashbang, room::THROW_POWER), "blocked");
    // Aimed at the wall beside the doorway
    let (sim, d) = flash_scene(0.0, &[]);
    assert!(!throw_goes_in(&sim, &d, HUMAN, eye, [200.0, eye[1], 100.0], Grenade::Flashbang, room::THROW_POWER), "the wall beside it");
}

#[test]
fn no_flashbang_aim_is_given_where_none_goes_in() {
    let (sim, d) = flash_scene(100.0, &[([-50.0, 0.0, 85.0], [50.0, 400.0, 90.0])]);
    assert!(checked_aim(&sim, &d, HUMAN, sim.players[HUMAN].player.pos, Grenade::Flashbang, true).is_none());
    let (sim, d) = flash_scene(0.0, &[]);
    let aim = checked_aim(&sim, &d, HUMAN, sim.players[HUMAN].player.pos, Grenade::Flashbang, true).expect("straight through");
    assert!(throw_goes_in(&sim, &d, HUMAN, thrown_from(&sim, HUMAN, &aim), aim.at, Grenade::Flashbang, room::THROW_POWER));
}

// Places beside the frame, for a doorway the stack's own places throw nothing through

#[test]
fn places_beside_the_frame_are_on_the_team_side_out_of_the_doorway_line() {
    let (sim, d) = flash_scene(0.0, &[]);
    let places: Vec<V3> = beside_places(&sim, &d, HUMAN, |_| true).collect();
    assert_eq!(places.len(), 16, "two ways back, four out, each side: {places:?}");
    assert!(places.iter().all(|&p| d.depth(p) < 0.0 && d.across(p).abs() > d.width * 0.5), "{places:?}");
    let side = d.across(sim.players[HUMAN].player.pos) >= 0.0;
    assert!(places[..8].iter().all(|&p| (d.across(p) >= 0.0) == side), "his side of the doorway first: {places:?}");
}

#[test]
fn a_place_beside_the_frame_he_cannot_walk_to_is_not_tried() {
    let (sim, d) = flash_scene(0.0, &[]);
    assert!(beside_places(&sim, &d, HUMAN, |_| false).next().is_none());
    let kept: Vec<V3> = beside_places(&sim, &d, HUMAN, |p| d.across(p) > 0.0).collect();
    assert!(kept.len() == 8 && kept.iter().all(|&p| d.across(p) > 0.0), "{kept:?}");
}

#[test]
fn a_place_beside_the_frame_inside_a_wall_is_not_tried() {
    // A wall over every place on one side, thin enough that each is within a man's width of its faces: a place deep in a
    // thick block has none near it, and is left out by the walk grid instead (the test above)
    let (sim, d) = flash_scene(0.0, &[([60.0, 0.0, -10.0], [220.0, 400.0, 35.0])]);
    let places: Vec<V3> = beside_places(&sim, &d, HUMAN, |_| true).collect();
    assert!(places.len() == 8 && places.iter().all(|&p| p[0] < 0.0), "{places:?}");
}

/// An elite team of one with a flashbang at the wide doorway, `blocked` or not, run for 30 s
fn elite_flash_round(blocked: bool) -> (Vec<Event>, Vec<String>) {
    let at = [0.0, 0.0, 60.0];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at }]);
    sim.blast_rules = true;
    let mut boxes = vec![([-900.0, 0.0, 95.0], [-45.0, 400.0, 105.0]), ([45.0, 0.0, 95.0], [900.0, 400.0, 105.0])];
    if blocked {
        boxes.push(([-45.0, 0.0, 95.0], [45.0, 400.0, 105.0]));
    }
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &boxes);
    add_wide_door(&mut sim, 100.0);
    sim.door_states[0].open = 1.0;
    let slot = squad.others[0].members[0].slot;
    squad.set_ai(RainbowAi::Elite, 7);
    squad.set_switches(crate::sim::squad::elite::Switches { entries: false, ..Default::default() });
    carry(&mut sim, slot, GrenadeDef::flashbang(), 2);
    let events = go(&mut sim, &mut squad, 30.0);
    let said = squad.events.iter().filter_map(|e| match e { AiEvent::Team { detail, .. } => Some(detail.clone()), _ => None }).collect();
    (events, said)
}

#[test]
fn an_elite_team_with_no_way_in_keeps_its_flashbang_and_says_why() {
    let (events, said) = elite_flash_round(true);
    assert!(events.iter().all(|e| !matches!(e, Event::Flash { .. })), "{said:?}");
    assert!(said.iter().any(|d| d.contains("enters without the flashbang")), "{said:?}");
    assert!(said.iter().all(|d| !d.contains("went in")), "{said:?}");
}

#[test]
fn an_elite_team_says_a_flashbang_went_in_when_it_did() {
    let (events, said) = elite_flash_round(false);
    let bang = events.iter().find_map(|e| match e { Event::Flash { point, .. } => Some(*point), _ => None }).unwrap_or_else(|| panic!("{said:?}"));
    assert!(bang[2] > 100.0, "past the doorway: {bang:?}");
    assert!(said.iter().any(|d| d == "a flashbang went in"), "{said:?}");
}

// A follower who holds up a swinging leaf walks back off it, shut door or not
#[test]
fn a_follower_who_holds_up_a_swinging_leaf_walks_back_off_it() {
    let (mut sim, mut squad, l, f) = at_a_shut_door(&[Step::WaitFor { code: 1 }], [-230.0, 0.0, 0.0]);
    let leaf = ([-2.0, 0.0, 0.0], [2.0, 200.0, 100.0]);
    sim.world = crate::collision::CollisionWorld::floor_with_moving_door(0.0, 3000.0, &[], leaf, crate::door::Motion::Swing { angle: std::f32::consts::FRAC_PI_2 });
    sim.doors = sim.world.doors().cloned().collect();
    sim.door_states = vec![crate::door::DoorState { opening: true, ..Default::default() }];
    sim.double_doors = true;
    sim.players[f].player.pos = [32.0, 0.0, 50.0];
    sim.players[f].door_met = Some(0);
    // Searching, no one is on his follow
    squad.others[0].members[1].on_follow = false;
    let backs = |squad: &mut Squad, sim: &Sim| {
        let t = &mut squad.others[0];
        t.scripts.clear();
        t.back_off_followers(sim, &[l, f]);
        t.scripts.iter().filter(|s| s.slot == f && s.back && s.keep_pace).count()
    };
    assert_eq!(backs(&mut squad, &sim), 1);
    sim.double_doors = false;
    assert_eq!(backs(&mut squad, &sim), 0);
}

// A man walking back off a leaf keeps the run and the crouch of his own walk; any other script runs, upright
#[test]
fn a_man_backing_off_a_leaf_keeps_his_run_and_his_crouch() {
    let script = |keep_pace| super::Script { slot: 0, yaw: 0.0, pitch: 0.0, grenade: false, fire: false, gun: false, use_key: false, back: true, ahead: false, as_he_is: false, lean: 0, keep_pace, reload: false };
    let flags = |keep_pace, run, crouch| {
        let walk = Input { run, crouch, forward: true, ..Input::default() };
        let got = crate::sim::squad::script_input(&script(keep_pace), &walk, None, crouch);
        assert!(got.back && !got.forward);
        (got.run, got.crouch)
    };
    // A team under Blitz runs back, one that walks walks back, a crouched man stays crouched
    assert_eq!(flags(true, true, false), (true, false));
    assert_eq!(flags(true, false, false), (false, false));
    assert_eq!(flags(true, false, true), (false, true));
    assert_eq!(flags(false, false, true), (true, false));
    // A leader standing with no way to walk yet has his team's gait, not an input's that walks nowhere
    let got = crate::sim::squad::script_input(&script(true), &Input { run: true, ..Input::default() }, Some((false, true)), false);
    assert_eq!((got.run, got.crouch), (false, true));
}

// A leg that needs him nearer than the order's own reach is walked to the end: an object he is in reach of only
// close by is worked
#[test]
fn a_man_walks_on_until_the_object_is_in_reach_of_his_eyes() {
    let steps = [Step::ManipulateObject { name: "Keyboard".into() }];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &steps);
    (sim.original_brain, sim.fight_on_the_move, sim.plan_execution, sim.mission_objects) = (true, true, true, true);
    let man = squad.others[0].members[0].slot;
    let eye = sim.eye(man)[1] - sim.players[man].player.pos[1];
    sim.gadgets.objects.push(keyboard([-300.0, eye - 116.0, 100.0]));
    go(&mut sim, &mut squad, 20.0);
    assert!(sim.gadgets.objects[0].done, "he stands at {:?}", sim.players[man].player.pos);
}

// A man in reach of the object whose press finds none goes back to where his way to it began, and tries again from there
#[test]
fn a_man_in_reach_who_cannot_find_the_object_goes_back_and_tries_again() {
    let steps = [Step::ManipulateObject { name: "Keyboard".into() }];
    let (mut sim, mut squad) = two_teams(0, 1, (0.0, -200.0), &steps);
    (sim.charge_rules, sim.original_brain, sim.fight_on_the_move, sim.plan_execution, sim.mission_objects) = (true, true, true, true, true);
    let man = squad.others[0].members[0].slot;
    let eye = sim.eye(man)[1] - sim.players[man].player.pos[1];
    sim.gadgets.objects.push(keyboard([0.0, eye - 20.0, 100.0]));
    go(&mut sim, &mut squad, 0.1);
    // Beyond the object with a shut leaf between: in reach, and nothing found
    wall_off_the_object(&mut sim);
    let beyond = [0.0, 0.0, 190.0];
    sim.players[man].player.pos = beyond;
    go(&mut sim, &mut squad, TICK);
    assert!(squad.others[0].team.cur.as_ref().is_some_and(|r| r.back), "on his way back");
    // (the leaf unlocked, so his way goes through it)
    sim.gadgets.jammed.clear();
    sim.locked_doors = false;
    go(&mut sim, &mut squad, 4.0);
    assert!(flat(sim.players[man].player.pos, beyond) > 40.0, "stays at {:?}", sim.players[man].player.pos);
}

/// A leaf that will not open between the object at z = 100 and a man beyond it
fn wall_off_the_object(sim: &mut Sim) {
    add_wide_door(sim, 145.0);
    leaves_in_world(sim, &[145.0]);
    sim.locked_doors = true;
    sim.gadgets.jammed.push(0);
}

// A man of his own side on the line for a moment is no reason to leave the object: he waits and presses again
#[test]
fn a_man_on_the_line_for_a_moment_does_not_lose_the_step() {
    let steps = [Step::ManipulateObject { name: "Keyboard".into() }];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, 190.0), &steps);
    (sim.charge_rules, sim.original_brain, sim.fight_on_the_move, sim.plan_execution, sim.mission_objects) = (true, true, true, true, true);
    let man = squad.others[0].members[0].slot;
    let eye = sim.eye(man)[1] - sim.players[man].player.pos[1];
    sim.gadgets.objects.push(keyboard([-300.0, eye - 20.0, 100.0]));
    sim.players[HUMAN].player.pos = [-300.0, 0.0, 145.0];
    go(&mut sim, &mut squad, 1.0);
    assert!(squad.others[0].team.cur.is_some() && !sim.gadgets.objects[0].done, "{:?}", told(&squad.others[0]));
    sim.players[HUMAN].player.pos = [300.0, 0.0, -300.0];
    go(&mut sim, &mut squad, 10.0);
    assert!(sim.gadgets.objects[0].done, "{:?} at {:?}", told(&squad.others[0]), sim.players[man].player.pos);
}

// A way back that makes no headway leaves the step, as a leg does
#[test]
fn a_way_back_that_fails_leaves_the_step() {
    let steps = [Step::ManipulateObject { name: "Keyboard".into() }];
    let (mut sim, mut squad) = two_teams(0, 1, (0.0, -200.0), &steps);
    (sim.charge_rules, sim.original_brain, sim.fight_on_the_move, sim.plan_execution, sim.mission_objects) = (true, true, true, true, true);
    let man = squad.others[0].members[0].slot;
    let eye = sim.eye(man)[1] - sim.players[man].player.pos[1];
    sim.gadgets.objects.push(keyboard([0.0, eye - 20.0, 100.0]));
    go(&mut sim, &mut squad, 0.1);
    wall_off_the_object(&mut sim);
    sim.players[man].player.pos = [0.0, 0.0, 190.0];
    go(&mut sim, &mut squad, TICK);
    let r = squad.others[0].team.cur.as_mut().unwrap();
    assert!(r.back, "on his way back");
    (r.best, r.best_at) = (0.0, -100.0);
    go(&mut sim, &mut squad, 2.0 * TICK);
    assert!(squad.others[0].team.cur.is_none(), "{:?}", told(&squad.others[0]));
}

// The way back has its own clock: a fight that used up the leg's time does not keep him from going
#[test]
fn the_way_back_to_try_again_starts_its_own_clock() {
    let steps = [Step::ManipulateObject { name: "Keyboard".into() }];
    let (mut sim, mut squad) = two_teams(0, 1, (0.0, -200.0), &steps);
    (sim.charge_rules, sim.original_brain, sim.fight_on_the_move, sim.plan_execution, sim.mission_objects) = (true, true, true, true, true);
    let man = squad.others[0].members[0].slot;
    let eye = sim.eye(man)[1] - sim.players[man].player.pos[1];
    sim.gadgets.objects.push(keyboard([0.0, eye - 20.0, 100.0]));
    go(&mut sim, &mut squad, 0.1);
    wall_off_the_object(&mut sim);
    let beyond = [0.0, 0.0, 190.0];
    sim.players[man].player.pos = beyond;
    let r = squad.others[0].team.cur.as_mut().unwrap();
    (r.best, r.best_at) = (1.0, -100.0);
    go(&mut sim, &mut squad, TICK);
    sim.gadgets.jammed.clear();
    sim.locked_doors = false;
    go(&mut sim, &mut squad, 4.0);
    assert!(sim.players[man].player.pos[2] < 50.0, "stays at {:?}", sim.players[man].player.pos);
}

// A step begun on the side the object cannot be pressed from has no way to go back to: it is left
#[test]
fn a_step_begun_where_the_object_cannot_be_pressed_is_left() {
    let steps = [Step::ManipulateObject { name: "Keyboard".into() }];
    let (mut sim, mut squad) = two_teams(0, 1, (0.0, 190.0), &steps);
    (sim.charge_rules, sim.original_brain, sim.fight_on_the_move, sim.plan_execution, sim.mission_objects) = (true, true, true, true, true);
    let man = squad.others[0].members[0].slot;
    let eye = sim.eye(man)[1] - sim.players[man].player.pos[1];
    sim.gadgets.objects.push(keyboard([0.0, eye - 20.0, 100.0]));
    sim.players[HUMAN].player.pos = [300.0, 0.0, -300.0];
    wall_off_the_object(&mut sim);
    go(&mut sim, &mut squad, 5.0);
    assert!(!sim.gadgets.objects[0].done && squad.others[0].team.cur.is_none(), "{} {:?} at {:?}", sim.gadgets.objects[0].done, told(&squad.others[0]), sim.players[man].player.pos);
}

// The tick a man at work sees an enemy, the use key is up
#[test]
fn a_man_at_work_lets_go_the_tick_he_sees_an_enemy() {
    let steps = [Step::ManipulateObject { name: "Keyboard".into() }];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &steps);
    (sim.charge_rules, sim.original_brain, sim.fight_on_the_move, sim.plan_execution, sim.mission_objects) = (true, true, true, true, true);
    sim.operative_sight = true;
    let man = squad.others[0].members[0].slot;
    let eye = sim.eye(man)[1] - sim.players[man].player.pos[1];
    let mut o = keyboard([-300.0, eye - 20.0, 100.0]);
    o.minimum = Some(30.0);
    sim.gadgets.objects.push(o);
    sim.players[HUMAN].player.pos = [300.0, 0.0, -300.0];
    for _ in 0..(20.0 / TICK) as usize {
        if sim.is_working(man) {
            break;
        }
        go(&mut sim, &mut squad, TICK);
    }
    assert!(sim.is_working(man), "he set to work");
    let mut npc = terrorist_at([-300.0, 0.0, 380.0]);
    npc.mind.as_mut().unwrap().fire = Some(crate::weapon::Mode::Safety);
    sim.npcs.push(npc);
    go(&mut sim, &mut squad, TICK);
    assert!(squad.others[0].members[0].target().is_some(), "he sees him");
    assert!(!sim.players[man].use_holding && !sim.players[man].was_use, "still holds use");
}

// The one ray to a man's eyes must strike him: a thin wall right before him hides him
#[test]
fn a_thin_wall_just_before_a_man_hides_him() {
    let (mut sim, squad) = two_teams(0, 1, (-300.0, -200.0), &[]);
    (sim.original_brain, sim.fight_on_the_move) = (true, true);
    let man = squad.others[0].members[0].slot;
    sim.npcs.push(terrorist_at([0.0, 0.0, 111.0]));
    sim.players[man].player.pos = [0.0, 0.0, -200.0];
    let eye = sim.eye(man);
    assert!(super::super::eyes_on(&sim, man, eye, sim.npcs.len() - 1), "in the open");
    add_wide_door(&mut sim, 100.0);
    leaves_in_world(&mut sim, &[100.0]);
    assert!(!super::super::eyes_on(&sim, man, eye, sim.npcs.len() - 1), "seen through the wall");
}

// The carrier sets the charge with his feet within reach of the door's lock: one who stands a little further off goes on to it
#[test]
fn a_carrier_just_out_of_reach_of_the_lock_goes_on_to_it() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }]);
    (sim.original_brain, sim.fight_on_the_move) = (true, true);
    add_wide_door(&mut sim, 100.0);
    leaves_in_world(&mut sim, &[100.0]);
    arm_team(&mut sim, &squad.others[0]);
    let carrier = squad.others[0].members[0].slot;
    let lock = sim.doors[0].place([0.0, 100.0, 82.0], 0.0);
    for _ in 0..(12.0 / TICK) as usize {
        if squad.others[0].team.cur.as_ref().is_some_and(|r| r.stage == Stage::Place) {
            break;
        }
        go(&mut sim, &mut squad, TICK);
    }
    assert!(sim.gadgets.hold_of(carrier).is_none(), "not at work yet");
    let y = sim.players[carrier].player.pos[1];
    sim.players[carrier].player.pos = [lock[0] - 25.0, y, lock[2] - 62.2];
    let mut from = None;
    for _ in 0..(6.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        if from.is_none() && (sim.gadgets.hold_of(carrier).is_some() || !sim.gadgets.placed.is_empty()) {
            from = Some(flat(sim.players[carrier].player.pos, lock));
        }
    }
    let from = from.expect("he set to work");
    assert!(from <= 65.5, "from {from}");
}

/// The radio lines of the kinds `names` waiting to be said, with who says each and whether it waits for an idle radio
fn radio(squad: &mut Squad, names: &[&str]) -> Vec<(&'static str, usize, bool)> {
    squad.take_said().into_iter().filter_map(|s| match s.line {
        Line::Kind(k) => names.contains(&voice::KINDS[k as usize]).then(|| (voice::KINDS[k as usize], s.speaker, s.idle)),
        _ => None,
    }).collect()
}

#[test]
fn the_carrier_says_he_places_the_charge_once_and_that_it_is_ready_when_it_is_set() {
    for mine in [true, false] {
        let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }]);
        add_wide_door(&mut sim, 100.0);
        leaves_in_world(&mut sim, &[100.0]);
        arm_team(&mut sim, &squad.others[0]);
        let carrier = squad.others[0].members[0].slot;
        let mut heard = Vec::new();
        for _ in 0..(24.0 / TICK) as usize {
            // A carrier a person plays says neither
            sim.players[carrier].ai_played = mine;
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            let set = !sim.gadgets.placed.is_empty();
            heard.extend(radio(&mut squad, &["chrgp", "chrgr"]).into_iter().map(|l| (l, set)));
        }
        assert!(sim.gadgets.blown.contains(&0), "the step ran");
        let want: &[((&str, usize, bool), bool)] = if mine { &[(("chrgp", carrier, false), false), (("chrgr", carrier, false), true)] } else { &[] };
        assert_eq!(heard, want);
    }
}

// A carrier within reach whose placing does not begin says nothing of placing
#[test]
fn the_carrier_does_not_say_he_places_a_charge_he_cannot_put_there() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }]);
    // The leaf is not in the world: the charge finds no face to go on
    add_wide_door(&mut sim, 100.0);
    arm_team(&mut sim, &squad.others[0]);
    let carrier = squad.others[0].members[0].slot;
    let mut heard = Vec::new();
    for _ in 0..(20.0 / TICK) as usize {
        sim.players[carrier].ai_played = true;
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        assert!(sim.gadgets.hold_of(carrier).is_none() && sim.gadgets.placed.is_empty());
        heard.extend(radio(&mut squad, &["chrgp"]));
    }
    assert!(flat(sim.players[carrier].player.pos, sim.doors[0].center(0.0)) < 100.0, "he came to it");
    assert_eq!(heard, []);
}

#[test]
fn the_man_who_would_shoot_a_lock_with_a_friend_in_the_way_says_make_way_to_his_own_team() {
    let Some(shotgun) = kit_gun("pw_shotgun.wpn") else { return };
    for own_team in [true, false] {
        let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }]);
        add_wide_door(&mut sim, 100.0);
        sim.door_destroyed = false;
        if own_team {
            squad.team.number = squad.others[0].team.number;
        }
        let shooter = squad.others[0].members[2].slot;
        sim.arm(shooter, &[(shotgun.clone(), 3)]);
        // The player stands in the doorway, between the shooter and the lock
        let c = sim.doors[0].center(0.0);
        sim.players[HUMAN].player.pos = [c[0], 0.0, c[2] - 25.0];
        let mut heard = Vec::new();
        for i in 0..(16.0 / TICK) as usize {
            go(&mut sim, &mut squad, TICK);
            heard.extend(radio(&mut squad, &["mkwy"]).into_iter().map(|(_, who, _)| (i as f32 * TICK, who)));
        }
        if !own_team {
            assert!(heard.is_empty(), "another team's: {heard:?}");
            continue;
        }
        assert!(heard.len() >= 2 && heard.iter().all(|h| h.1 == shooter), "{heard:?} {:?}", detail_of(&squad, "info"));
        assert!(heard.windows(2).all(|w| w[1].0 - w[0].0 >= 4.4 - TICK), "{heard:?}");
    }
}

#[test]
fn an_ai_man_who_shoots_a_teammate_down_says_so_once() {
    use crate::combat::{BodyPart, Facing};
    use crate::sim::{Cause, Wound, PLAYER_HP};
    let shot = || Wound::Shot(BodyPart::Torso, Facing::Front);
    // (who shoots, whether by a blast, what is said)
    for (by_me, blast, said) in [(false, false, true), (true, false, false), (false, true, false)] {
        let (mut sim, mut squad) = room(2);
        squad.set_plan(0, &[], true);
        go(&mut sim, &mut squad, 0.5);
        squad.take_said();
        let (mate, other) = (squad.members[0].slot, squad.members[1].slot);
        // The box room's players are not to be hurt unless the test says so
        sim.god = false;
        sim.players[other].ai_played = true;
        let by = if by_me { HUMAN } else { other };
        let at = sim.players[mate].player.pos;
        sim.friend_downs.clear();
        // A wound that leaves him standing is nothing to own up to
        sim.hurt_player(mate, Some(sim.occupant(by)), 5.0, at, shot(), Cause::Shot, &mut Vec::new());
        squad.call_out(&sim, HUMAN);
        assert!(radio(&mut squad, &["mur"]).is_empty());
        let (wound, cause) = if blast { (Wound::Blast(Facing::Front), Cause::Grenade) } else { (shot(), Cause::Shot) };
        sim.hurt_player(mate, Some(sim.occupant(by)), PLAYER_HP * 2.0, at, wound, cause, &mut Vec::new());
        squad.call_out(&sim, HUMAN);
        assert_eq!(radio(&mut squad, &["mur"]), if said { vec![("mur", other, false)] } else { vec![] }, "by me {by_me}, blast {blast}");
        // Hit again where he lies: no more of it
        sim.friend_downs.clear();
        sim.hurt_player(mate, Some(sim.occupant(by)), 5.0, at, shot(), Cause::Shot, &mut Vec::new());
        squad.call_out(&sim, HUMAN);
        assert!(radio(&mut squad, &["mur"]).is_empty());
    }
}

#[test]
fn the_go_code_answer_goes_by_the_speed_and_one_third_each() {
    use super::go_answer;
    let kind = |k: Option<u8>| k.map(|k| voice::KINDS[k as usize]);
    for (speed, under, over) in [(RoeSpeed::Normal, 0.49, 0.5), (RoeSpeed::Blitz, 0.74, 0.75)] {
        assert_eq!(kind(go_answer(RoeMode::Engage, speed, under, 0.0)), Some("cmon"));
        assert_eq!(kind(go_answer(RoeMode::Engage, speed, over, 0.0)), None);
    }
    assert_eq!(go_answer(RoeMode::Engage, RoeSpeed::Cautious, 0.0, 0.0), None);
    for mode in [RoeMode::Recon, next_mode(RoeMode::Engage), next_mode(next_mode(next_mode(RoeMode::Engage)))] {
        assert_eq!(go_answer(mode, RoeSpeed::Blitz, 0.0, 0.0), None, "{mode:?}");
    }
    for (third, name) in [(0.32, "cmon"), (0.33, "gogo"), (0.66, "gogo"), (0.67, "mvit"), (0.99, "mvit")] {
        assert_eq!(kind(go_answer(RoeMode::Engage, RoeSpeed::Blitz, 0.0, third)), Some(name), "{third}");
    }
}

#[test]
fn a_leader_whose_go_code_comes_may_answer_it_when_the_radio_is_quiet() {
    for (speed, played) in [(RoeSpeed::Blitz, true), (RoeSpeed::Cautious, true), (RoeSpeed::Blitz, false)] {
        let mut answers = 0;
        for trial in 0..20 {
            let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[Step::WaitFor { code: 0 }, mv(-300.0, 0.0)]);
            go(&mut sim, &mut squad, 0.5 + trial as f32 * 0.1);
            squad.others[0].team.speed = speed;
            squad.take_said();
            squad.give_go_code(&sim, 0);
            let leader = squad.others[0].members[0].slot;
            for _ in 0..30 {
                sim.players[leader].ai_played = played;
                go(&mut sim, &mut squad, TICK);
            }
            let said = radio(&mut squad, &["cmon", "gogo", "mvit"]);
            assert!(said.len() <= 1 && said.iter().all(|s| (s.1, s.2) == (leader, true)), "{said:?}");
            answers += said.len();
        }
        if played && speed == RoeSpeed::Blitz {
            assert!((8..20).contains(&answers), "{answers}");
        } else {
            assert_eq!(answers, 0, "{speed:?} {played}");
        }
    }
}

// An elite team at a grenade doorway shoots the terrorist who comes out at it (the owner's round: the thrower died with his
// flashbang in hand)

/// A team of `men` under `ai` with a flashbang step at the wide doorway, its door open; the first of them carries it
fn guard_scene(men: usize, ai: RainbowAi) -> (Sim, Squad, usize) {
    let at = [0.0, 0.0, 60.0];
    let (mut sim, mut squad) = two_teams(0, men, (-300.0, -200.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at }]);
    sim.blast_rules = true;
    let boxes = [([-900.0, 0.0, 95.0], [-45.0, 400.0, 105.0]), ([45.0, 0.0, 95.0], [900.0, 400.0, 105.0])];
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &boxes);
    add_wide_door(&mut sim, 100.0);
    sim.door_states[0].open = 1.0;
    let slot = squad.others[0].members[0].slot;
    squad.set_ai(ai, 7);
    carry(&mut sim, slot, GrenadeDef::flashbang(), 2);
    (sim, squad, slot)
}

/// Where the man who comes out stands
const OUT_AT: V3 = [0.0, 0.0, 75.0];

/// Run until `when` says so, for 20 s at most
fn tick_until(sim: &mut Sim, squad: &mut Squad, events: &mut Vec<Event>, when: impl Fn(&Sim) -> bool) -> bool {
    for _ in 0..(20.0 / TICK) as usize {
        if when(sim) {
            return true;
        }
        let input = stand(sim);
        events.extend(squad.tick(sim, HUMAN, input));
    }
    false
}

/// A terrorist steps out at the doorway: his index
fn comes_out(sim: &mut Sim) -> usize {
    sim.npcs.push(blind_terrorist_at(OUT_AT));
    sim.npcs.len() - 1
}

fn taking_out(slot: usize) -> impl Fn(&Sim) -> bool {
    move |sim| sim.players[slot].equipped_grenade && sim.players[slot].charge_from.is_none() && sim.players[slot].throw.is_none()
}

fn winding_up(slot: usize) -> impl Fn(&Sim) -> bool {
    move |sim| sim.players[slot].charge_from.is_some_and(|from| sim.time - from > 0.2)
}

fn threw(events: &[Event]) -> usize {
    logs(events).iter().filter(|l| l.contains("threw a grenade at")).count()
}

/// How long after the man came out the thrower's first round went, seconds
fn first_round(sim: &mut Sim, squad: &mut Squad, events: &mut Vec<Event>, slot: usize) -> Option<f32> {
    let (ammo, from) = (sim.players[slot].ammo, sim.time);
    tick_until(sim, squad, events, |s| s.players[slot].ammo < ammo || s.time - from > 2.0);
    (sim.players[slot].ammo < ammo).then(|| sim.time - from)
}

fn shoots_instead(when: impl Fn(&Sim) -> bool) {
    let (mut sim, mut squad, slot) = guard_scene(1, RainbowAi::Elite);
    let mut events = Vec::new();
    assert!(tick_until(&mut sim, &mut squad, &mut events, when), "{:?}", detail_of(&squad, "info"));
    comes_out(&mut sim);
    let took = first_round(&mut sim, &mut squad, &mut events, slot).expect("he shoots");
    eprintln!("first round {took:.2} s after the man came out");
    assert!(!sim.players[slot].equipped_grenade, "the grenade is away");
    assert_eq!(sim.players[slot].grenade_counts(), [2], "and not thrown");
    assert_eq!(threw(&events), 0);
}

#[test]
fn an_elite_thrower_taking_his_grenade_out_shoots_the_man_who_steps_out() {
    let (_, _, slot) = guard_scene(1, RainbowAi::Elite);
    shoots_instead(taking_out(slot));
}

#[test]
fn an_elite_thrower_winding_up_puts_it_away_and_shoots_the_man_who_steps_out() {
    let (_, _, slot) = guard_scene(1, RainbowAi::Elite);
    shoots_instead(winding_up(slot));
}

#[test]
fn an_elite_throw_that_has_left_the_hand_goes_on() {
    let (mut sim, mut squad, slot) = guard_scene(1, RainbowAi::Elite);
    let mut events = Vec::new();
    assert!(tick_until(&mut sim, &mut squad, &mut events, |s| s.players[slot].throw.is_some_and(|t| t.thrown)));
    comes_out(&mut sim);
    events.extend(go(&mut sim, &mut squad, 15.0));
    assert_eq!(threw(&events), 1);
    assert!(told(&squad).contains(&("GrenadeRoom".to_string(), "done")), "{:?}", detail_of(&squad, "skipped"));
}

#[test]
fn an_elite_throw_starts_over_after_the_fight_with_the_same_grenade() {
    let (mut sim, mut squad, slot) = guard_scene(1, RainbowAi::Elite);
    let mut events = Vec::new();
    assert!(tick_until(&mut sim, &mut squad, &mut events, winding_up(slot)));
    let n = comes_out(&mut sim);
    first_round(&mut sim, &mut squad, &mut events, slot).expect("he shoots");
    sim.npcs[n].removed = true;
    events.extend(go(&mut sim, &mut squad, 20.0));
    assert_eq!(threw(&events), 1, "{:?}", detail_of(&squad, "skipped"));
    assert_eq!(sim.players[slot].grenade_counts(), [1]);
    assert!(told(&squad).contains(&("GrenadeRoom".to_string(), "done")), "{:?}", detail_of(&squad, "skipped"));
    assert!(!told(&squad).contains(&("GrenadeRoom".to_string(), "skipped")));
}

#[test]
fn an_elite_throw_waits_on_a_fight_no_longer_than_the_hold_limit() {
    use crate::sim::brain::pinned::HOLD_CAP;
    let (mut sim, mut squad, slot) = guard_scene(1, RainbowAi::Elite);
    let mut events = Vec::new();
    assert!(tick_until(&mut sim, &mut squad, &mut events, winding_up(slot)));
    let n = comes_out(&mut sim);
    let from = sim.time;
    let mut thrown_at = None;
    for _ in 0..((HOLD_CAP + 12.0) / TICK) as usize {
        // He is never brought down
        sim.npcs[n] = blind_terrorist_at(OUT_AT);
        let input = stand(&sim);
        events.extend(squad.tick(&mut sim, HUMAN, input));
        if thrown_at.is_none() && threw(&events) > 0 {
            thrown_at = Some(sim.time - from);
        }
    }
    let at = thrown_at.unwrap_or_else(|| panic!("never thrown: {:?}", detail_of(&squad, "skipped")));
    assert!(at >= HOLD_CAP, "thrown {at} s after the man came out");
}

#[test]
fn a_man_of_the_stack_with_no_spot_covers_the_doorway_while_one_opens_or_throws() {
    let (mut sim, mut squad, slot) = guard_scene(3, RainbowAi::Elite);
    // Walls beside the doorway: the stack has a place a side, and the third man none
    let boxes = [
        ([-900.0, 0.0, 95.0], [-45.0, 400.0, 105.0]), ([45.0, 0.0, 95.0], [900.0, 400.0, 105.0]),
        ([-190.0, 0.0, -30.0], [-180.0, 400.0, 95.0]), ([180.0, 0.0, -30.0], [190.0, 400.0, 95.0]),
    ];
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &boxes);
    let mut events = Vec::new();
    assert!(tick_until(&mut sim, &mut squad, &mut events, taking_out(slot)), "{:?}", detail_of(&squad, "info"));
    events.extend(go(&mut sim, &mut squad, 0.1));
    let t = &squad.others[0];
    let r = t.team.cur.as_ref().expect("the step");
    let with_spot: Vec<usize> = r.spots.iter().map(|s| s.slot).collect();
    assert_eq!(with_spot.len(), 2, "the scene has a man with no spot");
    let cover: Vec<usize> = t.spots.iter().filter(|s| !with_spot.contains(&s.slot) && flat(s.face, [0.0, 0.0, 100.0]) < 1.0).map(|s| s.slot).collect();
    assert_eq!(cover.len(), 1, "one man covers: {:?}", t.spots);
    assert!(cover[0] != slot && r.opener != Some(cover[0]));
    let man = cover[0];
    let ammo = sim.players[man].ammo;
    comes_out(&mut sim);
    events.extend(go(&mut sim, &mut squad, 1.5));
    assert!(sim.players[man].ammo < ammo, "and fires at him");
}

#[test]
fn an_original_thrower_throws_as_before_with_a_man_in_the_doorway() {
    let (mut sim, mut squad, slot) = guard_scene(1, RainbowAi::Original);
    let mut events = Vec::new();
    assert!(tick_until(&mut sim, &mut squad, &mut events, winding_up(slot)));
    comes_out(&mut sim);
    events.extend(go(&mut sim, &mut squad, 3.0));
    assert_eq!(threw(&events), 1, "{:?}", detail_of(&squad, "skipped"));
}

#[test]
fn with_doorguard_off_an_elite_thrower_throws_as_before() {
    let (mut sim, mut squad, slot) = guard_scene(1, RainbowAi::Elite);
    squad.set_switches(crate::sim::squad::elite::Switches::parse("doorguard").unwrap());
    let mut events = Vec::new();
    assert!(tick_until(&mut sim, &mut squad, &mut events, winding_up(slot)));
    comes_out(&mut sim);
    events.extend(go(&mut sim, &mut squad, 3.0));
    assert_eq!(threw(&events), 1, "{:?}", detail_of(&squad, "skipped"));
}

#[test]
fn an_elite_carrier_setting_a_charge_shoots_the_man_who_steps_out_and_then_breaches() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }]);
    add_wide_door(&mut sim, 100.0);
    leaves_in_world(&mut sim, &[100.0]);
    arm_team(&mut sim, &squad.others[0]);
    squad.set_ai(RainbowAi::Elite, 7);
    // By the original's rules setting it takes a while
    sim.charge_rules = true;
    let slot = squad.others[0].members[0].slot;
    let mut events = Vec::new();
    assert!(tick_until(&mut sim, &mut squad, &mut events, |s| s.gadgets.hold_of(slot).is_some()), "{:?}", detail_of(&squad, "skipped"));
    // Beside the shut leaf, on the team's side
    sim.npcs.push(blind_terrorist_at([-70.0, 0.0, 70.0]));
    let n = sim.npcs.len() - 1;
    first_round(&mut sim, &mut squad, &mut events, slot).expect("he shoots");
    assert!(sim.gadgets.placed.is_empty(), "the charge was not set");
    sim.npcs[n].removed = true;
    events.extend(go(&mut sim, &mut squad, 40.0));
    assert!(sim.gadgets.blown.contains(&0), "{:?} {:?}", detail_of(&squad, "info"), detail_of(&squad, "skipped"));
}

/// Where a man `off` from the thrower stands, seen by him through the doorway
fn through_the_door(sim: &Sim, slot: usize, off: f32) -> V3 {
    let from = sim.players[slot].player.pos;
    let (dx, dz) = (-from[0], 100.0 - from[2]);
    let far = dx.hypot(dz);
    [from[0] + dx / far * off, 0.0, from[2] + dz / far * off]
}

/// The thrower, winding up, sees a man `off` away through the doorway and fights him rather than throw
fn fights_one_at(off: f32) {
    let (mut sim, mut squad, slot) = guard_scene(1, RainbowAi::Elite);
    let mut events = Vec::new();
    assert!(tick_until(&mut sim, &mut squad, &mut events, winding_up(slot)));
    let at = through_the_door(&sim, slot, off);
    sim.npcs.push(blind_terrorist_at(at));
    events.extend(go(&mut sim, &mut squad, 0.5));
    assert!(!sim.players[slot].equipped_grenade, "the grenade is away: {:?}", detail_of(&squad, "info"));
    assert_eq!(threw(&events), 0);
    let ammo = sim.players[slot].ammo;
    events.extend(go(&mut sim, &mut squad, 3.0));
    assert!(sim.players[slot].ammo < ammo, "and he shoots");
}

#[test]
fn an_elite_thrower_fights_a_man_eight_metres_off() {
    fights_one_at(800.0);
}

#[test]
fn an_elite_thrower_fights_a_man_twenty_four_metres_off() {
    fights_one_at(2400.0);
}

#[test]
fn a_man_who_has_given_up_does_not_stop_an_elite_throw() {
    let (mut sim, mut squad, slot) = guard_scene(1, RainbowAi::Elite);
    let mut events = Vec::new();
    assert!(tick_until(&mut sim, &mut squad, &mut events, winding_up(slot)));
    let n = comes_out(&mut sim);
    sim.npcs[n].mind.as_mut().unwrap().spent = Some(crate::sim::terrorist::Spent::Surrendered);
    events.extend(go(&mut sim, &mut squad, 3.0));
    assert_eq!(threw(&events), 1, "{:?}", detail_of(&squad, "info"));
}

#[test]
fn a_man_who_gives_up_in_the_fight_ends_it() {
    let (mut sim, mut squad, slot) = guard_scene(1, RainbowAi::Elite);
    let mut events = Vec::new();
    assert!(tick_until(&mut sim, &mut squad, &mut events, winding_up(slot)));
    let n = comes_out(&mut sim);
    events.extend(go(&mut sim, &mut squad, 0.1));
    sim.npcs[n] = blind_terrorist_at(OUT_AT);
    sim.npcs[n].mind.as_mut().unwrap().spent = Some(crate::sim::terrorist::Spent::Surrendered);
    events.extend(go(&mut sim, &mut squad, 10.0));
    assert_eq!(threw(&events), 1, "{:?}", detail_of(&squad, "info"));
}

#[test]
fn a_recon_thrower_who_may_not_fire_throws_as_before() {
    let (mut sim, mut squad, slot) = guard_scene(1, RainbowAi::Elite);
    squad.others[0].team.mode = RoeMode::Recon;
    let mut events = Vec::new();
    assert!(tick_until(&mut sim, &mut squad, &mut events, winding_up(slot)));
    comes_out(&mut sim);
    events.extend(go(&mut sim, &mut squad, 3.0));
    assert_eq!(threw(&events), 1, "{:?}", detail_of(&squad, "info"));
}

#[test]
fn a_friend_in_the_line_for_good_does_not_keep_an_elite_throw_waiting() {
    use crate::sim::brain::pinned::HOLD_CAP;
    let (mut sim, mut squad, slot) = guard_scene(1, RainbowAi::Elite);
    // His team's bullets hurt, so he holds his fire for a friend
    squad.set_switches(crate::sim::squad::elite::Switches::parse("friends").unwrap());
    let mut events = Vec::new();
    assert!(tick_until(&mut sim, &mut squad, &mut events, winding_up(slot)));
    let at = through_the_door(&sim, slot, 800.0);
    let between = through_the_door(&sim, slot, 500.0);
    let n = sim.npcs.len();
    sim.npcs.push(blind_terrorist_at(at));
    let from = sim.time;
    let mut thrown_at = None;
    for _ in 0..((HOLD_CAP + 12.0) / TICK) as usize {
        sim.npcs[n] = blind_terrorist_at(at);
        sim.players[HUMAN].player.pos = between;
        let input = stand(&sim);
        events.extend(squad.tick(&mut sim, HUMAN, input));
        if thrown_at.is_none() && threw(&events) > 0 {
            thrown_at = Some(sim.time - from);
        }
    }
    let at = thrown_at.unwrap_or_else(|| panic!("never thrown: {:?}", detail_of(&squad, "info")));
    assert!(at <= HOLD_CAP + 10.0, "thrown {at} s after");
}

/// Every grenade in the air is put back on the team's side of the doorway, so that it goes off short
fn kept_short(sim: &mut Sim) {
    for g in &mut sim.thrown {
        g.grenade.pos = [0.0, 100.0, -50.0];
        g.grenade.vel = [0.0; 3];
    }
}

#[test]
fn a_go_code_already_given_is_not_asked_for_again_after_a_long_fight() {
    use crate::sim::brain::pinned::HOLD_CAP;
    let at = [0.0, 0.0, 60.0];
    let (mut sim, mut squad, slot) = guard_scene(1, RainbowAi::Elite);
    squad.others[0].set_plan(1, &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: 0, at }], false);
    let mut events = go(&mut sim, &mut squad, 6.0);
    assert!(!sim.players[slot].equipped_grenade, "he waits for the code");
    squad.give_go_code(&sim, 0);
    assert!(tick_until(&mut sim, &mut squad, &mut events, winding_up(slot)), "{:?}", detail_of(&squad, "info"));
    let n = comes_out(&mut sim);
    for _ in 0..((HOLD_CAP + 12.0) / TICK) as usize {
        sim.npcs[n] = blind_terrorist_at(OUT_AT);
        let input = stand(&sim);
        events.extend(squad.tick(&mut sim, HUMAN, input));
    }
    assert_eq!(threw(&events), 1, "{:?}", detail_of(&squad, "info"));
}

#[test]
fn a_fight_gives_an_elite_team_no_more_flashbangs_for_a_step() {
    let (mut sim, mut squad, slot) = guard_scene(1, RainbowAi::Elite);
    carry(&mut sim, slot, GrenadeDef::flashbang(), 3);
    let mut events = Vec::new();
    let (mut n, mut over) = (None, f32::INFINITY);
    for _ in 0..(60.0 / TICK) as usize {
        kept_short(&mut sim);
        // The man comes out as the second one is wound up
        if n.is_none() && threw(&events) == 1 && winding_up(slot)(&sim) {
            n = Some(comes_out(&mut sim));
            over = sim.time + 1.0;
        }
        if let Some(i) = n.filter(|_| sim.time > over) {
            sim.npcs[i].removed = true;
        }
        let input = stand(&sim);
        events.extend(squad.tick(&mut sim, HUMAN, input));
    }
    assert!(n.is_some(), "{:?}", detail_of(&squad, "info"));
    assert_eq!(threw(&events), 2, "as many as with no fight: {:?}", detail_of(&squad, "info"));
}

/// Whether the man at `slot` is set to cover the doorway from where he stands
fn covers_from(sim: &Sim, t: &Squad, slot: usize) -> bool {
    let at = sim.players[slot].player.pos;
    t.spots.iter().any(|s| s.slot == slot && flat(s.at, at) < 1.0 && flat(s.face, [0.0, 0.0, 100.0]) < 1.0)
}

#[test]
fn a_man_of_the_stack_who_is_not_at_his_spot_does_not_count_as_cover() {
    let (mut sim, mut squad, slot) = guard_scene(3, RainbowAi::Elite);
    let mut events = Vec::new();
    assert!(tick_until(&mut sim, &mut squad, &mut events, taking_out(slot)), "{:?}", detail_of(&squad, "info"));
    let third = squad.others[0].members[2].slot;
    assert_eq!(squad.others[0].team.cur.as_ref().map(|r| r.spots.len()), Some(3), "the scene gives him a spot");
    sim.players[third].player = Player::new([0.0, 0.0, -200.0]);
    events.extend(go(&mut sim, &mut squad, TICK));
    assert!(covers_from(&sim, &squad.others[0], third), "{:?}", squad.others[0].spots);
}

#[test]
fn a_man_at_his_spot_who_cannot_see_the_doorway_does_not_count_as_cover() {
    let (mut sim, mut squad, slot) = guard_scene(4, RainbowAi::Elite);
    // Two places on one side of the doorway and one on the other, and the fourth man none
    let mut boxes = vec![
        ([-900.0, 0.0, 95.0], [-45.0, 400.0, 105.0]), ([45.0, 0.0, 95.0], [900.0, 400.0, 105.0]),
        ([-190.0, 0.0, -30.0], [-180.0, 400.0, 95.0]), ([270.0, 0.0, -30.0], [280.0, 400.0, 95.0]),
    ];
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &boxes);
    let mut events = Vec::new();
    assert!(tick_until(&mut sim, &mut squad, &mut events, taking_out(slot)), "{:?}", detail_of(&squad, "info"));
    let (third, fourth) = (squad.others[0].members[2].slot, squad.others[0].members[3].slot);
    let spot = squad.others[0].team.cur.as_ref().and_then(|r| r.spots.iter().find(|s| s.slot == third).copied()).expect("his spot");
    assert!(flat(sim.players[third].player.pos, spot.at) < 40.0 && spot.at[0] > 160.0, "he stands at it, far side: {spot:?}");
    // Something between him and the doorway
    boxes.push(([150.0, 0.0, -30.0], [160.0, 400.0, 60.0]));
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &boxes);
    events.extend(go(&mut sim, &mut squad, TICK));
    assert!(covers_from(&sim, &squad.others[0], fourth), "{:?}", squad.others[0].spots);
}

#[test]
fn the_cover_of_a_man_shooting_a_lock_keeps_out_of_his_line_to_the_lock() {
    let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -200.0), &[mv(-300.0, 0.0)]);
    add_wide_door(&mut sim, 100.0);
    squad.set_ai(RainbowAi::Elite, 7);
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    let (d, doors) = doorway_near(&sim, [0.0, 0.0, 100.0], [0.0, 0.0, 0.0]).expect("the doorway");
    let (lo, hi) = sim.knobs[doors[0]].expect("the latch");
    let latch = sim.doors[doors[0]].place(std::array::from_fn(|k| (lo[k] + hi[k]) * 0.5), 0.0);
    let from = [-300.0, 0.0, -200.0];
    let line = [d.centre[0] - from[0], d.centre[2] - from[2]];
    let long = line[0].hypot(line[1]);
    let mut side = [-line[1] / long, line[0] / long];
    let off = (latch[0] - d.centre[0]) * side[0] + (latch[2] - d.centre[2]) * side[1];
    if off < 0.0 {
        side = [-side[0], -side[1]];
    }
    assert!(off.abs() * 0.9 > 4.0, "the latch is off the doorway's middle: {latch:?}");
    // Just clear of the line to the middle, on the latch's side, so inside the line to the latch
    let clear = 2.0 * crate::sim::HIT_RADIUS + 2.0;
    let in_line = [from[0] + line[0] * 0.9 + side[0] * clear, 0.0, from[2] + line[1] * 0.9 + side[1] * clear];
    sim.players[slots[0]].player = Player::new(from);
    sim.players[slots[1]].player = Player::new(in_line);
    sim.players[slots[2]].player = Player::new([150.0, 0.0, -250.0]);
    let mut r = Running::new(Queued { step: Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }, order: false, search: false }, sim.time);
    (r.doors, r.opener) = (doors, Some(slots[0]));
    squad.others[0].door_cover(&sim, &slots, &r, &d, slots[0], None);
    let cover: Vec<usize> = squad.others[0].spots.iter().map(|s| s.slot).collect();
    assert_eq!(cover, [slots[2]]);
}

/// A man of `squad`'s second team stands at a spot of a step. Every way, he is stepped as far as the step back
/// (`body_clearance`) would let him stand: from none of those places may he walk back
fn no_step_from_his_spot_walks_him_back(mut sim: Sim, mut squad: Squad) {
    let t = &squad.others[0];
    let Some(spot) = t.spots.first().copied() else { panic!("no man at a spot: {:?}", told(&squad)) };
    let slot = spot.slot;
    sim.body_clearance = true;
    for _ in 0..60 {
        go(&mut sim, &mut squad, TICK);
    }
    let feet = sim.players[slot].player.pos;
    assert!(flat(feet, spot.at) <= SPOT_ARRIVE, "{feet:?} is not at {:?}", spot.at);
    let mut refused = 0;
    for way in 0..8 {
        let (x, z) = (way as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
        let farthest = (1..=40).map(|d| [feet[0] + x * d as f32, feet[2] + z * d as f32])
            .take_while(|&to| sim.place_will_do(crate::sim::Actor::Player(slot), feet, to, feet).is_ok()).last();
        let Some(to) = farthest else { refused += 1; continue };
        let mut walked = 0;
        sim.players[slot].player.pos = [to[0], feet[1], to[1]];
        for _ in 0..60 {
            go(&mut sim, &mut squad, TICK);
            walked += u32::from(sim.players[slot].moved_speed > 0.0);
        }
        assert_eq!(walked, 0, "way {way}: stepped to {to:?}, he walked back to {:?} (spot {:?})", sim.players[slot].player.pos, spot.at);
        sim.players[slot].player.pos = feet;
        go(&mut sim, &mut squad, TICK);
    }
    assert!(refused < 8, "no way at all to step him: the test shows nothing");
}

#[test]
fn a_man_at_a_held_post_is_not_stepped_off_it() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[Step::Defend { at: [-200.0, 0.0, 100.0], code: 0 }]);
    go(&mut sim, &mut squad, 10.0);
    no_step_from_his_spot_walks_him_back(sim, squad);
}

#[test]
fn a_man_of_a_stack_is_not_stepped_off_it() {
    let (mut sim, mut squad) = two_teams(0, 2, (-200.0, -250.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: 1, at: [0.0, 0.0, 60.0] }]);
    add_wide_door(&mut sim, 100.0);
    let slot = squad.others[0].members[0].slot;
    carry(&mut sim, slot, GrenadeDef::flashbang(), 1);
    go(&mut sim, &mut squad, 12.0);
    no_step_from_his_spot_walks_him_back(sim, squad);
}

// A leg through a door another man left at rest part open: the leader sends it on and walks through, under either AI
#[test]
fn a_leader_opens_a_door_left_part_open_and_walks_through() {
    for ai in [RainbowAi::Original, RainbowAi::Elite] {
        for open in [0.1f32, 0.5, 0.9] {
            // The leg's door named at the start (`leader_at_a_door`), or met by walking into it
            for named in [true, false] {
                if !named && open > 0.1 {
                    continue;
                }
                let (mut sim, mut squad) = two_teams(0, 1, (0.0, -60.0), &[mv(0.0, 300.0)]);
                add_wide_door(&mut sim, 100.0);
                // It opens away from him: he stands clear of the swing
                sim.doors[0].motion = crate::door::Motion::Swing { angle: -1.5 };
                leaves_in_world(&mut sim, &[100.0]);
                // Walls beside the doorway, so that the way is through it
                sim.world.add_wall_span(100.0, -600.0, -45.0, 200.0);
                sim.world.add_wall_span(100.0, 45.0, 600.0, 200.0);
                (sim.plan_execution, sim.free_doors) = (true, true);
                // The doors' rules of a game: a leaf is held by a man in its way
                (sim.double_doors, sim.animated_doors) = (true, true);
                squad.set_ai(ai, 3);
                squad.others[0].set_ai(ai, 3);
                sim.door_states[0] = crate::door::DoorState { open, opening: true, aim: Some(open), ..Default::default() };
                sim.world.set_door_open(0, open);
                if named {
                    go(&mut sim, &mut squad, TICK);
                    squad.others[0].team.cur.as_mut().expect("on the leg").leg_door = Some(LegDoor { door: 0, gathered: false, since: 0.0, look_at: 0.0, shot: false });
                }
                // Walked: a man put on past the door is not through it
                let (mut far, mut jump) = (f32::MIN, 0.0f32);
                for _ in 0..(8.0 / TICK) as usize {
                    let was = lead(&sim, &squad.others[0]);
                    go(&mut sim, &mut squad, TICK);
                    let now = lead(&sim, &squad.others[0]);
                    far = far.max(past_door(now));
                    jump = jump.max(now[2] - was[2]);
                }
                let at = lead(&sim, &squad.others[0]);
                assert!(sim.door_states[0].open >= 1.0 && jump < 20.0, "{ai:?} at {open}, named {named}: a step of {jump}, {at:?} {:?} {:?}", sim.door_states[0], told(&squad));
                // (met by walking into it, the box room, which has no rooms of its own, takes the point for this side)
                assert!(!named || far > 100.0, "{ai:?} at {open}: {at:?} {:?}", told(&squad));
            }
        }
    }
}

/// par+: rainbow_ai
#[test]
fn the_openers_time_counts_from_the_end_of_the_lock_work_and_the_door_is_forced_at_most_once() {
    let at = [0.0, 0.0, 60.0];
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at }]);
    add_wide_door(&mut sim, 100.0);
    squad.set_ai(RainbowAi::Elite, 1);
    sim.locked_doors = true;
    sim.gadgets.locked.push(0);
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    for &s in &slots {
        carry(&mut sim, s, GrenadeDef::flashbang(), 3);
        // Slow hands: the lock takes longer than the opener's time
        sim.players[s].electronics = 40.0;
    }
    let mut picked = 0.0;
    for _ in 0..(40.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if slots.iter().any(|&s| sim.is_picking(s)) {
            picked += TICK;
            assert!(!detail_of(&squad, "info").iter().any(|d| d.contains("did not open it")), "while he picks: {:?}", detail_of(&squad, "info"));
        }
    }
    assert!(picked > 5.0, "the scene needs a lock that takes longer than 5 s: {picked}");
    let forced = detail_of(&squad, "info").into_iter().filter(|d| d.contains("did not open it")).count();
    assert!(forced <= 1, "{forced} times");
}

/// Every line the player's message line showed over `seconds`
fn shown(sim: &mut Sim, squad: &mut Squad, seconds: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for _ in 0..(seconds / TICK).round() as usize {
        let input = stand(sim);
        squad.tick(sim, HUMAN, input);
        let said = &sim.players[HUMAN].message.0;
        if !said.is_empty() && !lines.contains(said) {
            lines.push(said.clone());
        }
    }
    lines
}

/// par+: rainbow_ai
#[test]
fn an_order_called_off_tells_the_player_why_on_the_message_line() {
    // The frag of a_frag_is_called_off_when..., given as an order: the message says why, in plain words
    let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -200.0), &[]);
    add_wide_door(&mut sim, 100.0);
    squad.set_ai(RainbowAi::Elite, 1);
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    for &s in &slots {
        sim.players[s].grenades_left = 0;
    }
    carry(&mut sim, slots[1], GrenadeDef::frag(), 2);
    // A small room behind the door with the player in it: every throw through it ends near him
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-900.0, 0.0, 95.0], [-45.0, 400.0, 105.0]), ([45.0, 0.0, 95.0], [900.0, 400.0, 105.0]), ([-900.0, 0.0, 420.0], [900.0, 400.0, 440.0])]);
    sim.players[HUMAN].player = Player::new([0.0, 0.0, 350.0]);
    sim.god = false;
    squad.others[0].push_front(Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at: [0.0, 0.0, 60.0] });
    let said = shown(&mut sim, &mut squad, 16.0);
    assert!(said.iter().any(|l| l.ends_with("Frag called off: too close")), "{said:?} {:?}", told(&squad));
}

/// par+: rainbow_ai
#[test]
fn an_order_nobody_can_carry_out_says_what_is_missing() {
    for (grenade, words) in [(Grenade::Flashbang, "No flashbangs"), (Grenade::FragGrenade, "No frags")] {
        let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[]);
        add_wide_door(&mut sim, 100.0);
        squad.set_ai(RainbowAi::Elite, 1);
        for s in squad.others[0].members.iter().map(|m| m.slot).collect::<Vec<_>>() {
            sim.players[s].grenades_left = 0;
            sim.equip(s, &[]);
        }
        squad.others[0].push_front(Step::GrenadeRoom { grenade, n: -1, at: [0.0, 0.0, 60.0] });
        let said = shown(&mut sim, &mut squad, 3.0);
        assert!(said.iter().any(|l| l.ends_with(words)), "{said:?}");
    }
}

/// par+: rainbow_ai
#[test]
fn a_plan_step_of_a_team_no_one_ordered_is_skipped_without_a_word() {
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at: [0.0, 0.0, 60.0] }]);
    add_wide_door(&mut sim, 100.0);
    squad.set_ai(RainbowAi::Elite, 1);
    for s in squad.others[0].members.iter().map(|m| m.slot).collect::<Vec<_>>() {
        sim.players[s].grenades_left = 0;
        sim.equip(s, &[]);
    }
    let said = shown(&mut sim, &mut squad, 3.0);
    assert!(!detail_of(&squad, "skipped").is_empty());
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn an_order_replaced_by_another_tells_the_player_why() {
    let (mut sim, mut squad) = room(1);
    add_wide_door(&mut sim, 100.0);
    squad.set_ai(RainbowAi::Elite, 1);
    carry(&mut sim, squad.members[0].slot, GrenadeDef::frag(), 2);
    squad.push_front(Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at: [0.0, 0.0, 60.0] });
    shown(&mut sim, &mut squad, 0.5);
    squad.command(&mut sim, HUMAN, Command::TeamDefend);
    let said = shown(&mut sim, &mut squad, 1.0);
    assert!(said.iter().any(|l| l.contains("Frag called off: another order")), "{said:?}");
}

#[test]
fn two_reasons_of_one_tick_are_both_told() {
    let mut told = None;
    also_tell(&mut told, "Frag called off: too close".to_string());
    also_tell(&mut told, "B: No door".to_string());
    assert_eq!(told.as_deref(), Some("Frag called off: too close; B: No door"));
}

/// A team of `n` set out on a Snipe and given its spots, with a man to shoot at `200` units ahead of member `k`
fn at_a_snipe(n: usize) -> (Sim, Squad) {
    let step = Step::Snipe { at: [-200.0, 0.0, 100.0], target: [300.0, 0.0, 100.0], code: 1 };
    let (mut sim, mut squad) = two_teams(0, n, (-300.0, -200.0), &[step]);
    sim.original_brain = true;
    go(&mut sim, &mut squad, 12.0);
    assert!(squad.others[0].team.snipe().expect("the list").entries.iter().all(|e| e.placed));
    (sim, squad)
}

/// A man who can neither see nor die, ahead of the Snipe entry `k`
fn mark_ahead(sim: &mut Sim, squad: &Squad, k: usize) -> usize {
    let e = squad.others[0].team.snipe().unwrap().entries[k].clone();
    let (dx, dz) = (e.face[0] - e.at[0], e.face[2] - e.at[2]);
    let len = dx.hypot(dz);
    sim.npcs.push(blind_terrorist_at([e.at[0] + dx / len * 200.0, 0.0, e.at[2] + dz / len * 200.0]));
    e.slot
}

/// How many rounds `slot` fires in the next `seconds`
fn rounds(sim: &mut Sim, squad: &mut Squad, slot: usize, seconds: f32) -> usize {
    go(sim, squad, seconds).iter().filter(|e| matches!(e, Event::Shot { player, .. } if *player == slot)).count()
}

#[test]
fn a_snipe_shooter_holds_his_fire_until_sniper_control_or_the_window_lets_him() {
    let (mut sim, mut squad) = at_a_snipe(1);
    assert!(squad.snipers_hold(), "the mission starts on hold");
    let man = mark_ahead(&mut sim, &squad, 0);
    assert_eq!(rounds(&mut sim, &mut squad, man, 4.0), 0, "on hold");
    // An enemy he sees aimed at the team a moment ago: the window is open
    squad.others[0].watch.free_until = sim.time + 4.0;
    assert!(rounds(&mut sim, &mut squad, man, 3.0) > 0, "in the window");
    go(&mut sim, &mut squad, 2.0);
    assert_eq!(rounds(&mut sim, &mut squad, man, 3.0), 0, "the window has shut");
    squad.command(&mut sim, HUMAN, Command::TeamSniperControl);
    assert!(!squad.snipers_hold());
    assert!(rounds(&mut sim, &mut squad, man, 4.0) > 0, "cleared to fire");
}

#[test]
fn a_snipe_shooter_cleared_to_fire_shoots_on_recon_too() {
    let (mut sim, mut squad) = at_a_snipe(1);
    squad.others[0].team.mode = RoeMode::Recon;
    squad.command(&mut sim, HUMAN, Command::TeamSniperControl);
    let man = mark_ahead(&mut sim, &squad, 0);
    assert!(rounds(&mut sim, &mut squad, man, 4.0) > 0);
}

#[test]
fn a_guard_at_a_snipe_fires_only_in_the_window() {
    let (mut sim, mut squad) = at_a_snipe(3);
    squad.command(&mut sim, HUMAN, Command::TeamSniperControl);
    let k = squad.others[0].team.snipe().unwrap().entries.iter().position(|e| !e.shooter).expect("a guard");
    let man = mark_ahead(&mut sim, &squad, k);
    assert_eq!(rounds(&mut sim, &mut squad, man, 4.0), 0, "no one aims at the team");
    squad.others[0].watch.free_until = sim.time + 5.0;
    assert!(rounds(&mut sim, &mut squad, man, 4.0) > 0, "one does");
}

#[test]
fn an_elite_team_starts_with_its_snipers_cleared_as_before() {
    let (mut sim, mut squad) = room(1);
    squad.set_ai(RainbowAi::Elite, 1);
    assert!(!squad.snipers_hold() && squad.sniper_control());
    squad.command(&mut sim, HUMAN, Command::TeamSniperControl);
    assert!(squad.snipers_hold());
    squad.command(&mut sim, HUMAN, Command::TeamSniperControl);
    assert!(!squad.snipers_hold());
}

/// `clear_course` with a level file: its three rooms, the doorway to each next one, and in the
/// second room a path node at its doorway (`node`), or none
fn sht_course(node: bool) -> (Sim, Squad) {
    use crate::sht::{Area, Grid, Link, Node, Room, Sht};
    let (mut sim, squad) = clear_course();
    let spans = [(-500.0, -180.0), (-180.0, 180.0), (180.0, 500.0)];
    let link = |k: usize, x: f32| Link {
        ends: [(k, 0), (k + 1, 0)], nodes: [0, if node || k > 0 { 0 } else { u32::MAX }],
        line: [[x, -160.0], [x, 160.0]], normal: [1.0, 0.0], points: [[x - 20.0, 0.0, 0.0], [x + 20.0, 0.0, 0.0]],
        ..Link::default()
    };
    let rooms = spans.iter().enumerate().map(|(k, &(lo, hi))| {
        let bounds = [lo, -10.0, -500.0, hi, 300.0, 500.0];
        let grid = Grid { min: [lo, -500.0], max: [hi, 500.0], cells: [1, 1], cover: vec![vec![]], walls: vec![vec![]], floors: vec![] };
        let nodes = vec![Node { pos: [(lo + hi) * 0.5, 0.0, 0.0], edges: vec![] }];
        let links = [vec![0], vec![0, 1], vec![1]][k].clone();
        let area = Area { name: "a".into(), bounds, levels: vec![1.0], nodes, links, chains: vec![], floor_tris: vec![0, 1], cover: vec![], grid };
        let floor_tris = crate::sht::tests::square(lo, -500.0, hi, 500.0, 0.0).to_vec();
        Room { name: (k + 1).to_string(), floor_tris, walls: vec![], areas: vec![area], floors: vec![], bounds, cells: [1; 3] }
    }).collect();
    sim.sht = Some(Sht { rooms, links: vec![link(0, -180.0), link(1, 180.0)] });
    (sim, squad)
}

/// The course's team watched, at `mode` and `speed`
fn course_watched((mut sim, mut squad): (Sim, Squad), mode: RoeMode, speed: RoeSpeed) -> (Sim, Squad) {
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    (squad.others[0].team.mode, squad.others[0].team.speed) = (mode, speed);
    (sim, squad)
}

fn entry_clear(squad: &Squad) -> Option<&Running> {
    squad.others[0].team.cur.as_ref().and_then(|r| r.entry_clear.as_deref())
}

/// Tick until the team starts to clear a room, at most `seconds`: whether it did
fn until_clearing(sim: &mut Sim, squad: &mut Squad, seconds: f32) -> bool {
    for _ in 0..(seconds / TICK) as usize {
        if entry_clear(squad).is_some() {
            return true;
        }
        go(sim, squad, TICK);
    }
    false
}

#[test]
fn a_stock_team_clears_rooms_only_in_assault_or_infiltrate_and_never_at_blitz() {
    use RoeMode::{Engage, Escort, Recon, SilentEngage};
    use RoeSpeed::{Blitz, Cautious, Normal};
    for mode in [Engage, SilentEngage, Recon, Escort] {
        for speed in [Blitz, Normal, Cautious] {
            let (mut sim, mut squad) = course_watched(clear_course(), mode, speed);
            let clears = matches!(mode, Engage | SilentEngage) && speed != Blitz;
            assert_eq!(until_clearing(&mut sim, &mut squad, 8.0), clears, "{mode:?} {speed:?}");
        }
    }
}

#[test]
fn a_clear_starts_before_the_doorway_and_is_laid_out_from_the_rooms_node() {
    let (mut sim, mut squad) = course_watched(sht_course(true), RoeMode::Engage, RoeSpeed::Normal);
    assert!(until_clearing(&mut sim, &mut squad, 8.0));
    let x = lead(&sim, &squad.others[0])[0];
    assert!((-340.0..-180.0).contains(&x), "he starts at x {x}");
    let spots = &entry_clear(&squad).unwrap().spots;
    assert!(!spots.is_empty());
    for s in spots {
        assert!((flat(s.at, [0.0, 0.0, 0.0]) - 180.0).abs() < 1.0, "{:?} is not round the node", s.at);
    }
}

#[test]
fn a_room_with_no_node_at_its_doorway_counts_as_cleared_at_once() {
    let (mut sim, mut squad) = course_watched(sht_course(false), RoeMode::Engage, RoeSpeed::Normal);
    while lead(&sim, &squad.others[0])[0] < 0.0 && sim.time < 8.0 {
        go(&mut sim, &mut squad, TICK);
        assert!(entry_clear(&squad).is_none());
    }
    assert!(sim.cleared_rooms.contains(&2), "{:?}", sim.cleared_rooms);
}

#[test]
fn every_man_runs_to_his_place_in_a_room_clear_the_leader_too() {
    for speed in [RoeSpeed::Normal, RoeSpeed::Cautious] {
        let (mut sim, mut squad) = course_watched(sht_course(true), RoeMode::Engage, speed);
        let slot = squad.others[0].members[0].slot;
        let pace = |sim: &mut Sim, squad: &mut Squad| {
            let before = sim.players[slot].player.pos;
            go(sim, squad, 0.15);
            flat(sim.players[slot].player.pos, before) / 0.15
        };
        go(&mut sim, &mut squad, 0.15);
        let walking = pace(&mut sim, &mut squad);
        assert!(until_clearing(&mut sim, &mut squad, 8.0), "{speed:?}");
        go(&mut sim, &mut squad, 0.1);
        let clearing = pace(&mut sim, &mut squad);
        assert!(clearing > walking * 1.3, "{speed:?}: {clearing} against a walk of {walking}");
    }
}

#[test]
fn a_clear_ends_after_three_and_a_half_seconds_with_a_man_still_on_his_way() {
    let (mut sim, mut squad) = course_watched(sht_course(true), RoeMode::Engage, RoeSpeed::Normal);
    assert!(until_clearing(&mut sim, &mut squad, 8.0));
    let began = sim.time;
    let other = squad.others[0].members[1].slot;
    while entry_clear(&squad).is_some() && sim.time - began < 20.0 {
        sim.players[other].player.pos = [-450.0, 0.0, 300.0];
        go(&mut sim, &mut squad, TICK);
    }
    assert!((3.4..4.0).contains(&(sim.time - began)), "it took {}", sim.time - began);
    assert!(sim.cleared_rooms.contains(&2));
}

/// The course's team clearing its first room, under the original's brain, and the second man's slot
fn clearing_course() -> (Sim, Squad, usize) {
    let (mut sim, mut squad) = course_watched(sht_course(true), RoeMode::Engage, RoeSpeed::Normal);
    sim.original_brain = true;
    assert!(until_clearing(&mut sim, &mut squad, 8.0));
    let other = squad.others[0].members[1].slot;
    (sim, squad, other)
}

#[test]
fn an_enemy_who_cannot_be_put_down_does_not_keep_the_team_in_a_clear() {
    let (mut sim, mut squad, _) = clearing_course();
    let began = sim.time;
    sim.npcs.push(blind_terrorist_at([150.0, 0.0, 0.0]));
    while entry_clear(&squad).is_some() && sim.time - began < 20.0 {
        go(&mut sim, &mut squad, TICK);
    }
    assert!((3.4..4.0).contains(&(sim.time - began)), "it took {}", sim.time - began);
    assert!(sim.cleared_rooms.contains(&2));
}

#[test]
fn a_man_with_a_target_goes_on_to_his_place_in_a_clear_and_fires() {
    let (mut sim, mut squad, _) = clearing_course();
    let spots = entry_clear(&squad).unwrap().spots.clone();
    sim.npcs.push(blind_terrorist_at([150.0, 0.0, 0.0]));
    let mut there = vec![false; spots.len()];
    let mut fired = 0;
    while entry_clear(&squad).is_some() {
        fired += go(&mut sim, &mut squad, TICK).iter().filter(|e| matches!(e, Event::Shot { player, .. } if spots.iter().any(|s| s.slot == *player))).count();
        for (k, s) in spots.iter().enumerate() {
            there[k] |= flat(sim.players[s.slot].player.pos, s.at) <= SPOT_ARRIVE;
        }
    }
    assert!(!spots.is_empty() && there.iter().all(|&t| t), "{there:?}");
    assert!(fired > 0, "no shot");
}

#[test]
fn a_man_on_a_ladder_puts_off_the_end_of_a_clear() {
    let (mut sim, mut squad, other) = clearing_course();
    let began = sim.time;
    while sim.time - began < 20.0 {
        sim.players[other].ladder = Some(crate::ladder::OnLadder { index: 0, phase: crate::ladder::Phase::On { y: 0.0 }, lateral: 0.0, going_up: true });
        go(&mut sim, &mut squad, TICK);
        assert!(entry_clear(&squad).is_some(), "ended at {}", sim.time - began);
    }
    sim.players[other].ladder = None;
    go(&mut sim, &mut squad, 0.2);
    assert!(entry_clear(&squad).is_none());
}

#[test]
fn an_elite_team_walks_the_course_with_no_clear_of_the_original_kind() {
    let (sim, mut squad) = sht_course(true);
    squad.set_ai(RainbowAi::Elite, 7);
    let (mut sim, mut squad) = course_watched((sim, squad), RoeMode::Engage, RoeSpeed::Normal);
    assert!(!until_clearing(&mut sim, &mut squad, 8.0));
}

/// A man of the original brain sent from the room's corner on `step`, with or without a man he can see and cannot put
/// down: the seconds till he stands within 150 of `at` (at most 25), and the rounds he has fired
fn walks_to(step: Step, at: V3, enemy: bool) -> (f32, usize) {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -300.0), &[step]);
    sim.original_brain = true;
    squad.snipers_hold = Some(false);
    if enemy {
        sim.npcs.push(blind_terrorist_at([150.0, 0.0, 100.0]));
    }
    let slot = squad.others[0].members[0].slot;
    let mut fired = 0;
    let start = sim.time;
    while sim.time - start < 25.0 && flat(sim.players[slot].player.pos, at) > 150.0 {
        fired += go(&mut sim, &mut squad, TICK).iter().filter(|e| matches!(e, Event::Shot { player, .. } if *player == slot)).count();
    }
    (sim.time - start, fired)
}

#[test]
fn a_man_on_his_way_to_a_post_or_a_room_clear_walks_on_and_fires() {
    let at = [-200.0, 0.0, 200.0];
    let watch = [300.0, 0.0, 100.0];
    for step in [Step::Defend { at, code: 1 }, Step::Cover { at, watch, code: 1 }, Step::Snipe { at, target: watch, code: 1 }, Step::ClearRoom { at }] {
        let (calm, _) = walks_to(step.clone(), at, false);
        let (under_fire, fired) = walks_to(step.clone(), at, true);
        assert!(under_fire < calm + 1.5, "{step:?}: {under_fire} s against {calm}");
        assert!(fired > 0, "{step:?}: no shot");
    }
}

#[test]
fn a_man_on_a_plain_move_still_stops_for_an_enemy() {
    let at = [-200.0, 0.0, 200.0];
    let (calm, _) = walks_to(Step::MoveTo { at, flag: 0 }, at, false);
    let (under_fire, fired) = walks_to(Step::MoveTo { at, flag: 0 }, at, true);
    assert!(under_fire > calm + 5.0 && fired > 0, "{under_fire} s against {calm}, {fired} rounds");
}

#[test]
fn a_man_who_had_already_stopped_to_fight_is_not_walked_off_by_a_post_step() {
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -300.0), &[mv(-300.0, 300.0)]);
    sim.original_brain = true;
    sim.npcs.push(blind_terrorist_at([150.0, 0.0, 100.0]));
    go(&mut sim, &mut squad, 3.0);
    let slot = squad.others[0].members[0].slot;
    assert!(squad.others[0].members[0].target().is_some(), "he fights");
    squad.others[0].set_plan(1, &[Step::Defend { at: [-200.0, 0.0, 200.0], code: 1 }], false);
    let stood = sim.players[slot].player.pos;
    go(&mut sim, &mut squad, 3.0);
    assert!(flat(sim.players[slot].player.pos, stood) < 60.0, "he walked off");
}
#[test]
fn a_thrower_and_a_man_with_a_charge_walk_on_past_an_enemy_and_an_elite_team_does_as_it_did() {
    for step in [Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at: [0.0, 0.0, 60.0] }, Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }] {
        let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[step.clone()]);
        sim.original_brain = true;
        add_wide_door(&mut sim, 100.0);
        let slot = squad.others[0].members[0].slot;
        match step {
            Step::GrenadeRoom { .. } => carry(&mut sim, slot, GrenadeDef::frag(), 2),
            _ => sim.give_items(slot, &[(breaching_charge(), 1)]),
        }
        go(&mut sim, &mut squad, 0.5);
        assert!(squad.others[0].walks_on(&sim), "{step:?}");
        squad.others[0].set_ai(RainbowAi::Elite, 3);
        assert!(!squad.others[0].walks_on(&sim), "{step:?} elite");
    }
}


/// How long the team takes to come to the wait at the end of `LONG_WAY`
fn time_to_the_wait() -> f32 {
    let (mut sim, mut squad) = far_wait(true, &LONG_WAY);
    for _ in 0..(90.0 / TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if matches!(squad.others[0].team.current(), Some(Step::WaitFor { .. })) {
            return sim.time;
        }
    }
    panic!("the team never came to its wait");
}

/// Whether the wait at the end of `LONG_WAY` ends for a code given `early` seconds before the team came to it
fn code_given_early_ends_the_wait(ai: RainbowAi, early: f32) -> bool {
    let came = time_to_the_wait();
    let (mut sim, mut squad) = far_wait(true, &LONG_WAY);
    squad.others[0].ai = ai;
    if ai == RainbowAi::Original {
        let wait = came - early - sim.time;
        go(&mut sim, &mut squad, wait);
    } else {
        go(&mut sim, &mut squad, 2.0);
    }
    squad.give_go_code(&sim, 0);
    until_wait_done(&mut sim, &mut squad, 90.0).is_some()
}

#[test]
fn a_stock_teams_code_counts_for_five_seconds_and_no_longer_and_an_elite_team_keeps_it() {
    assert!(code_given_early_ends_the_wait(RainbowAi::Original, 4.0), "a code 4 s old was missed");
    assert!(!code_given_early_ends_the_wait(RainbowAi::Original, 6.0), "a code 6 s old counted");
    assert!(code_given_early_ends_the_wait(RainbowAi::Elite, 60.0), "an elite team lost the code given on its way");
}

#[test]
fn a_code_given_during_a_hold_ends_the_wait_and_the_team_walks_when_the_hold_ends() {
    for ai in [RainbowAi::Original, RainbowAi::Elite] {
        let steps = [Step::WaitFor { code: 0 }, Step::MoveTo { at: [300.0, 0.0, -200.0], flag: 0 }];
        let (mut sim, mut squad) = far_wait(true, &steps);
        squad.others[0].ai = ai;
        go(&mut sim, &mut squad, 1.0);
        squad.others[0].order = Order::Hold;
        go(&mut sim, &mut squad, 1.0);
        let stood = lead(&sim, &squad.others[0]);
        squad.give_go_code(&sim, 0);
        go(&mut sim, &mut squad, 10.0);
        let done = told(&squad).iter().any(|(s, w)| s == "WaitFor" && *w == "done");
        assert!(flat(lead(&sim, &squad.others[0]), stood) < 40.0, "{ai:?}: the held team walked");
        if ai == RainbowAi::Original {
            assert!(done, "the code did not end the wait of a held team");
            squad.others[0].order = Order::Follow;
            go(&mut sim, &mut squad, 3.0);
            assert!(flat(lead(&sim, &squad.others[0]), stood) > 150.0, "the team did not walk when the hold ended");
        } else {
            assert!(!done, "an elite team's held wait ran on");
        }
    }
}

#[test]
fn in_a_hold_the_men_behind_an_ai_leader_close_up_and_only_the_man_behind_the_player_stops() {
    // A team an AI leads
    for ai in [RainbowAi::Original, RainbowAi::Elite] {
        let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -300.0), &[]);
        squad.others[0].ai = ai;
        sim.original_brain = true;
        go(&mut sim, &mut squad, 1.0);
        let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
        squad.others[0].order = Order::Hold;
        let leader = sim.players[slots[0]].player.pos;
        sim.players[slots[2]].player.pos = [leader[0] + 600.0, leader[1], leader[2]];
        go(&mut sim, &mut squad, 6.0);
        let away = flat(sim.players[slots[2]].player.pos, sim.players[slots[1]].player.pos);
        assert!(flat(sim.players[slots[0]].player.pos, leader) < 40.0, "{ai:?}: the held leader walked");
        if ai == RainbowAi::Original {
            assert!(away < 250.0, "the last man did not close up: {away}");
        } else {
            assert!(away > 400.0, "an elite man moved in a hold: {away}");
        }
    }
    // The player's own
    let (mut sim, mut squad) = room(2);
    sim.original_brain = true;
    go(&mut sim, &mut squad, 1.0);
    let slots: Vec<usize> = squad.members.iter().map(|m| m.slot).collect();
    squad.command(&mut sim, HUMAN, crate::sim::squad::Command::Hold);
    let me = sim.players[HUMAN].player.pos;
    sim.players[slots[0]].player.pos = [me[0] + 350.0, me[1], me[2]];
    sim.players[slots[1]].player.pos = [me[0] + 700.0, me[1], me[2]];
    go(&mut sim, &mut squad, 6.0);
    let first = sim.players[slots[0]].player.pos;
    assert!(flat(first, me) > 300.0, "the man behind the player did not stop at once: {}", flat(first, me));
    let away = flat(sim.players[slots[1]].player.pos, first);
    assert!(away < 250.0, "the man behind him did not close up: {away}");
}

/// A charge set by an AI-led team of three whose last man is kept on a ladder, the go code Alpha
fn breach_with_a_man_on_a_ladder(ai: RainbowAi) -> (Sim, Squad, usize) {
    let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: 0 }]);
    add_wide_door(&mut sim, 100.0);
    add_door(&mut sim, [400.0, 0.0, 400.0]);
    leaves_in_world(&mut sim, &[100.0]);
    arm_team(&mut sim, &squad.others[0]);
    sim.plan_execution = true;
    squad.others[0].ai = ai;
    let last = squad.others[0].members[2].slot;
    // The best at demolitions leads: the man on the ladder is not the carrier
    sim.players[squad.others[0].members[0].slot].demolitions = 100.0;
    on_a_ladder(&mut sim, &mut squad, last, 20.0);
    assert!(!sim.gadgets.placed.is_empty(), "no charge was set: {:?}", detail_of(&squad, "skipped"));
    (sim, squad, last)
}

/// Tick for `seconds` with the man in `slot` on a ladder
fn on_a_ladder(sim: &mut Sim, squad: &mut Squad, slot: usize, seconds: f32) {
    for _ in 0..(seconds / TICK) as usize {
        sim.players[slot].ladder = Some(crate::ladder::OnLadder { index: 0, phase: crate::ladder::Phase::On { y: 0.0 }, lateral: 0.0, going_up: true });
        let input = stand(sim);
        squad.tick(sim, HUMAN, input);
    }
    sim.players[slot].ladder = None;
}

#[test]
fn a_charge_set_waits_for_a_man_on_a_ladder_and_then_for_its_code() {
    // Up within five seconds of the code, it goes off; later, the code has to be given again
    for (held, goes) in [(2.0, true), (6.0, false)] {
        let (mut sim, mut squad, last) = breach_with_a_man_on_a_ladder(RainbowAi::Original);
        squad.give_go_code(&sim, 0);
        on_a_ladder(&mut sim, &mut squad, last, held);
        assert!(sim.gadgets.blown.is_empty(), "set off with a man on a ladder");
        go(&mut sim, &mut squad, 1.0);
        assert_eq!(sim.gadgets.blown.contains(&0), goes, "a man held {held} s on a ladder");
        squad.give_go_code(&sim, 0);
        go(&mut sim, &mut squad, 1.0);
        assert!(sim.gadgets.blown.contains(&0), "not set off with all come up and the code given");
    }
    let (mut sim, mut squad, last) = breach_with_a_man_on_a_ladder(RainbowAi::Elite);
    squad.give_go_code(&sim, 0);
    on_a_ladder(&mut sim, &mut squad, last, 2.0);
    assert!(sim.gadgets.blown.contains(&0), "an elite team's breach changed");
}

mod grenade_order;
mod grenade_run;
mod radio_lines;

// By the motions (`Sim::throw_motion`) a teammate's room throw still goes through the doorway, his wait counted from
// the grenade's leaving
#[test]
fn a_throw_by_its_motion_still_goes_through_the_doorway_and_the_team_goes_on() {
    let at = [0.0, 0.0, 60.0];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at }, mv(-300.0, 0.0)]);
    sim.throw_motion = true;
    add_wide_door(&mut sim, 100.0);
    open_ground(&mut sim);
    let slot = squad.others[0].members[0].slot;
    sim.players[slot].grenades_left = 0;
    carry(&mut sim, slot, GrenadeDef::frag(), 1);
    let events = go(&mut sim, &mut squad, 20.0);
    let blasts: Vec<V3> = events.iter().filter_map(|e| match e { Event::Blast { point, .. } => Some(*point), _ => None }).collect();
    assert_eq!(blasts.len(), 1, "{blasts:?} {:?}", detail_of(&squad, "skipped"));
    assert!(past_door(blasts[0]) > 0.0, "{blasts:?}");
    assert_eq!(sim.players[slot].grenades_left, 0);
    assert!(!sim.players[slot].equipped_grenade, "after his last he draws his gun");
    assert!(told(&squad).contains(&("GrenadeRoom".to_string(), "done")));
    assert!(flat(lead(&sim, &squad.others[0]), [-300.0, 0.0, 0.0]) < 150.0, "and went on with its plan");
}

// An elite thrower stands to his throw until the grenade has left, and does not wait for good after it
#[test]
fn an_elite_man_throwing_by_the_motion_moves_off_only_once_the_grenade_has_left() {
    if crate::test_data_missing() {
        return;
    }
    let (mut sim, mut squad, slot) = guard_scene(1, RainbowAi::Elite);
    sim.throw_motion = true;
    sim.players[slot].grenades_left = 0;
    carry(&mut sim, slot, GrenadeDef::flashbang(), 1);
    let mut events = Vec::new();
    assert!(tick_until(&mut sim, &mut squad, &mut events, |s| s.players[slot].throw.is_some()), "{:?}", detail_of(&squad, "info"));
    let (from, began, start) = (sim.players[slot].player.pos, sim.time, sim.players[slot].throw.unwrap());
    assert!(start.motion != 0, "by his motion");
    assert!(tick_until(&mut sim, &mut squad, &mut events, |s| s.players[slot].throw.is_none_or(|t| t.thrown)));
    assert!(flat(sim.players[slot].player.pos, from) < 1.0, "he stood to it");
    assert!(sim.time - began > 0.5, "the grenade left {} s after he let go", sim.time - began);
    events.extend(go(&mut sim, &mut squad, 15.0));
    assert_eq!(threw(&events), 1);
    assert_eq!(sim.players[slot].grenades_left, 0, "it was his last");
    assert!(!sim.players[slot].equipped_grenade, "and he draws his gun");
    assert!(told(&squad).contains(&("GrenadeRoom".to_string(), "done")), "{:?}", detail_of(&squad, "skipped"));
}

// An Elite team on level dry ground with no scope goes bit for bit as it did before the pace rules
#[test]
fn an_elite_team_on_level_dry_ground_moves_bit_for_bit_with_the_pace_rules() {
    let run = |rule: bool| -> Vec<[u32; 3]> {
        let (mut sim, mut squad) = two_teams(0, 2, (0.0, -300.0), &[mv(0.0, 400.0)]);
        squad.set_ai(RainbowAi::Elite, 7);
        open_ground(&mut sim);
        sim.pace_rules = rule;
        let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
        (0..240).flat_map(|_| {
            go(&mut sim, &mut squad, TICK);
            slots.iter().map(|&s| sim.players[s].player.pos.map(f32::to_bits)).collect::<Vec<_>>()
        }).collect()
    };
    let with = run(true);
    assert!(f32::from_bits(with.last().unwrap()[2]) > -100.0, "they walked");
    assert_eq!(with, run(false));
}

#[test]
fn a_team_kept_from_its_door_by_reloading_opens_it_once_free() {
    for elite in [false, true] {
        let at = [0.0, 0.0, 60.0];
        let (mut sim, mut squad) = two_teams(0, 4, (-200.0, -250.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at }]);
        if elite {
            squad.set_ai(crate::sim::squad::RainbowAi::Elite, 7);
            for t in &mut squad.others {
                t.set_ai(crate::sim::squad::RainbowAi::Elite, 7);
            }
        }
        sim.hands_busy = true;
        add_wide_door(&mut sim, 100.0);
        let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
        carry(&mut sim, slots[1], GrenadeDef::flashbang(), 2);
        carry(&mut sim, slots[2], GrenadeDef::flashbang(), 2);
        // Every man's hands are at a reload for the first eight seconds
        const BUSY: f32 = 8.0;
        let mut opened = None;
        for _ in 0..(40.0 / TICK) as usize {
            for &slot in &slots {
                if sim.time < BUSY {
                    sim.players[slot].reload_until = Some(sim.time + 0.5);
                }
            }
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            if sim.door_states[0].opening && opened.is_none() {
                opened = Some(sim.time);
            }
        }
        let opened = opened.unwrap_or_else(|| panic!("elite {elite}: the door was never opened: {:?}", detail_of(&squad, "skipped")));
        assert!(opened >= BUSY, "elite {elite}: opened at {opened} with their hands full");
        println!("elite {elite}: opened at {opened}");
    }
}

/// Runs `seconds`, the player held at `at` all the while
fn go_with_player_at(sim: &mut Sim, squad: &mut Squad, at: V3, seconds: f32) {
    for _ in 0..(seconds / TICK).round() as usize {
        sim.players[HUMAN].player.pos = at;
        go(sim, squad, TICK);
    }
}

/// Against the leaf of the wide door, right before its latch
const BEFORE_LATCH: V3 = [37.0, 0.0, 88.0];

fn all_rounds(sim: &Sim, slot: usize) -> u32 {
    sim.players[slot].ammo + sim.players[slot].reserve
}

#[test]
fn no_round_is_fired_at_a_lock_with_a_man_against_the_door() {
    let Some((mut sim, mut squad, slots)) = no_charge_team(3, &[0], -1) else { return };
    let before = all_rounds(&sim, slots[0]);
    until_picked(&mut sim, &mut squad);
    go_with_player_at(&mut sim, &mut squad, BEFORE_LATCH, 10.0);
    assert!(shut(&sim), "{:?}", detail_of(&squad, "info"));
    assert_eq!(all_rounds(&sim, slots[0]), before);
}

#[test]
fn no_round_is_fired_while_a_man_crowds_the_shooter() {
    let Some((mut sim, mut squad, slots)) = no_charge_team(3, &[0], -1) else { return };
    let before = all_rounds(&sim, slots[0]);
    until_stage(&mut sim, &mut squad, Stage::Detonate);
    sim.players[slots[0]].player.pos = BREACH_POINT;
    let at = BREACH_POINT;
    go_with_player_at(&mut sim, &mut squad, [at[0], at[1], at[2] - 55.0], 10.0);
    assert!(shut(&sim), "{:?}", detail_of(&squad, "info"));
    assert_eq!(all_rounds(&sim, slots[0]), before);
}

#[test]
fn a_grenade_in_the_shooters_hand_is_put_away_not_thrown_at_the_door() {
    let Some((mut sim, mut squad, slots)) = no_charge_team(3, &[0], -1) else { return };
    sim.equip(slots[0], &[(Rc::new(GrenadeDef::frag()), 2)]);
    let shooter = until_picked(&mut sim, &mut squad);
    sim.players[shooter].equipped_grenade = true;
    go(&mut sim, &mut squad, 15.0);
    assert_eq!(sim.players[shooter].grenades_left, 2, "none thrown");
    assert!(!sim.players[shooter].equipped_grenade);
    assert!(!shut(&sim), "{:?}", detail_of(&squad, "info"));
}

#[test]
fn the_breach_presses_the_reload_of_an_empty_gun_itself() {
    let Some((mut sim, mut squad, _)) = no_charge_team(3, &[0], -1) else { return };
    let shooter = until_picked(&mut sim, &mut squad);
    // His own reload is pressed once while the breach holds his keys, and lost
    sim.players[shooter].ammo = 1;
    go_with_player_at(&mut sim, &mut squad, BEFORE_LATCH, 2.0);
    sim.players[shooter].ammo = 0;
    // (set by hand: no round of his went by the latch)
    squad.others[0].team.cur.as_mut().unwrap().lock.loaded = 0;
    let left = all_rounds(&sim, shooter);
    go_with_player_at(&mut sim, &mut squad, [-300.0, 0.0, -300.0], 12.0);
    assert!(all_rounds(&sim, shooter) < left, "ammo {} {:?}", sim.players[shooter].ammo, detail_of(&squad, "info"));
    go(&mut sim, &mut squad, 8.0);
    assert!(sim.players[shooter].ammo > 0, "and he loads again afterwards");
}

#[test]
fn the_door_work_waits_while_the_shooter_is_in_a_fight() {
    let Some((mut sim, mut squad, _)) = no_charge_team(1, &[0], -1) else { return };
    let shooter = until_picked(&mut sim, &mut squad);
    let at = sim.players[shooter].player.pos;
    sim.npcs.push(blind_terrorist_at([at[0] - 300.0, 0.0, at[2]]));
    sim.npcs[0].health.hp = 1.0e9;
    go(&mut sim, &mut squad, 10.0);
    assert!(squad.others[0].members[0].target().is_some(), "he fights him");
    assert!(shut(&sim), "{:?}", detail_of(&squad, "info"));
}

#[test]
fn a_man_who_never_leaves_the_line_has_each_shooter_try_and_then_the_door_opened_by_hand() {
    let Some((mut sim, mut squad, slots)) = no_charge_team(3, &[2, 1], -1) else { return };
    let before = (all_rounds(&sim, slots[2]), all_rounds(&sim, slots[1]));
    until_picked(&mut sim, &mut squad);
    go_with_player_at(&mut sim, &mut squad, BEFORE_LATCH, 70.0);
    assert!(says(&squad, "info", &format!("slot {} shoots the lock", slots[1])), "{:?}", detail_of(&squad, "info"));
    assert!(says(&squad, "info", "the door is opened"), "{:?}", detail_of(&squad, "info"));
    assert_eq!((all_rounds(&sim, slots[2]), all_rounds(&sim, slots[1])), before);
}

#[test]
fn a_shooter_who_cannot_reach_his_place_gives_it_to_the_next_man() {
    let Some((mut sim, mut squad, slots)) = no_charge_team(3, &[2, 1], -1) else { return };
    for _ in 0..(70.0 / TICK) as usize {
        sim.players[slots[2]].player.pos = [-900.0, 0.0, -900.0];
        go(&mut sim, &mut squad, TICK);
    }
    assert!(says(&squad, "done", "shot open"), "{:?} {:?}", told(&squad), detail_of(&squad, "info"));
    assert!(says(&squad, "info", &format!("slot {} shot the lock", slots[1])), "{:?}", detail_of(&squad, "info"));
}

#[test]
fn a_man_who_gets_no_nearer_is_not_waited_for_for_ever() {
    let Some((mut sim, mut squad, slots)) = no_charge_team(3, &[0], -1) else { return };
    sim.original_brain = true;
    for _ in 0..(50.0 / TICK) as usize {
        sim.players[slots[2]].player.pos = [-900.0, 0.0, -900.0];
        go(&mut sim, &mut squad, TICK);
    }
    assert!(!shut(&sim), "{:?} {:?}", told(&squad), detail_of(&squad, "info"));
}

#[test]
fn a_code_given_in_a_hold_sets_off_the_shot_as_it_does_the_charge() {
    for code in [0, -1] {
        // (one man: in a hold nobody behind him can walk from against him)
        let Some((mut sim, mut squad, slots)) = no_charge_team(1, &[0], code) else { return };
        sim.plan_execution = true;
        // A door that takes damage, its leaf where a round strikes it: any round on it counts
        let Ok(gunfire) = crate::gfcm::read(Path::new("data/kit/gfcm.txt")) else { return };
        (sim.door_destroyed, sim.gunfire) = (true, Some(gunfire));
        sim.world = crate::collision::CollisionWorld::floor_with_door(0.0, 3000.0, &[], ([-45.0, 0.0, 98.0], [45.0, 200.0, 102.0]));
        until_stage(&mut sim, &mut squad, Stage::Detonate);
        // The shooter stands within reach of the point: in a hold he walks no further
        sim.players[slots[0]].player.pos = BREACH_POINT;
        squad.hold_team(1, true);
        squad.give_go_code(&sim, 0);
        go(&mut sim, &mut squad, 10.0);
        assert!(!shut(&sim), "code {code}: {:?} {:?}", told(&squad), detail_of(&squad, "info"));
    }
}

#[test]
fn a_breach_of_two_leaves_shoots_the_one_that_is_shut() {
    let Some((mut sim, mut squad, _)) = no_charge_team(3, &[0], -1) else { return };
    add_wide_door(&mut sim, 110.0);
    sim.door_states[0].open = 1.0;
    let mut doors = vec![0, 1];
    assert!(super::shot_leaf_first(&sim, &mut doors));
    assert_eq!(doors, [1, 0]);
    // The step goes on while its leaf is shut, whatever the other does
    sim.door_states[0].open = 0.0;
    until_picked(&mut sim, &mut squad);
    squad.others[0].team.cur.as_mut().unwrap().doors = vec![0, 1];
    sim.door_states[1].open = 1.0;
    go(&mut sim, &mut squad, TICK);
    assert!(squad.others[0].team.cur.is_some() && detail_of(&squad, "done").is_empty(), "{:?}", detail_of(&squad, "done"));
}

#[test]
fn a_new_round_drops_the_step_under_way() {
    let Some((mut sim, mut squad, _)) = no_charge_team(3, &[0], -1) else { return };
    until_picked(&mut sim, &mut squad);
    squad.new_round();
    assert!(squad.others[0].team.cur.is_none());
}

#[test]
fn a_locked_door_on_the_way_is_not_worked_while_the_shooter_is_in_a_fight() {
    let Some(shotgun) = kit_gun("pw_shotgun.wpn") else { return };
    let (mut sim, mut squad) = leader_at_a_door(2);
    (sim.door_destroyed, sim.locked_doors) = (false, true);
    sim.gadgets.locked.push(0);
    let t = &mut squad.others[0];
    (t.team.mode, t.team.speed) = (RoeMode::Engage, RoeSpeed::Blitz);
    let mate = t.members[1].slot;
    sim.arm(mate, &[(shotgun, 3)]);
    sim.players[mate].demolitions = 90.0;
    for _ in 0..(20.0 / TICK) as usize {
        go(&mut sim, &mut squad, TICK);
        if squad.others[0].team.cur.as_ref().is_some_and(|r| r.opener == Some(mate)) {
            break;
        }
    }
    let at = sim.players[mate].player.pos;
    sim.npcs.push(blind_terrorist_at([at[0] - 250.0, 0.0, at[2]]));
    sim.npcs[0].health.hp = 1.0e9;
    go(&mut sim, &mut squad, 10.0);
    assert!(squad.others[0].members[1].target().is_some(), "he fights him");
    assert!(shut(&sim), "{:?}", detail_of(&squad, "info"));
}
