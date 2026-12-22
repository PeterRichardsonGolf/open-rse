//! Tests of the teams: each kind of plan step on the box room, the orders, the go codes, the
//! rules of engagement, the change of team, and a real plan with a wait in it.

use super::super::tests::{HUMAN, add_door, level, room, stand, terrorist_at};
use super::*;
use crate::equipment::{ChargeKind, GrenadeDef, ItemDef, ItemKind};
use crate::plan::{Grenade, RoeMode, RoeSpeed, Step};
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
fn the_speed_picks_the_gait_blitz_runs_normal_walks_cautious_crouches() {
    let top = |speed: RoeSpeed| {
        let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[Step::Speed(speed), mv(-300.0, 300.0)]);
        let mut fastest: f32 = 0.0;
        let mut crouched = false;
        for _ in 0..(3.0 / TICK) as usize {
            let input = stand(&sim);
            squad.tick(&mut sim, HUMAN, input);
            let p = &sim.players[squad.others[0].members[0].slot];
            fastest = fastest.max(p.moved_speed);
            crouched |= p.player.crouched;
        }
        (fastest, crouched)
    };
    let (blitz, blitz_crouched) = top(RoeSpeed::Blitz);
    let (normal, normal_crouched) = top(RoeSpeed::Normal);
    let (cautious, cautious_crouched) = top(RoeSpeed::Cautious);
    assert!(blitz > normal * 1.2 && normal > cautious * 1.1, "{blitz} {normal} {cautious}");
    assert!(!blitz_crouched && !normal_crouched && cautious_crouched);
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
    // Fire at will (the default): the sniper does not report
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[step.clone()]);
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
    squad.snipers_hold = true;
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
    // Two members: the second throws; the first, in the stack, can see where the frag's line ends
    // (the box room has no walls round its doorway), within 600 of it: the original calls it off
    let at = [0.0, 0.0, 60.0];
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[Step::GrenadeRoom { grenade: Grenade::FragGrenade, n: -1, at }, mv(-300.0, 0.0)]);
    add_wide_door(&mut sim, 100.0);
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    for &s in &slots {
        sim.players[s].grenades_left = 0;
    }
    carry(&mut sim, slots[1], GrenadeDef::frag(), 2);
    let events = go(&mut sim, &mut squad, 16.0);
    assert!(events.iter().all(|e| !matches!(e, Event::Blast { .. })), "no frag thrown");
    assert_eq!(sim.players[slots[1]].grenades_left, 2);
    let skipped = detail_of(&squad, "skipped");
    assert!(skipped.iter().any(|d| d.contains("the frag was called off") && d.contains(&format!("slot {}", slots[0]))), "{skipped:?}");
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

#[test]
fn a_flashbang_at_a_shut_door_stacks_the_team_on_both_sides_the_next_opens_and_the_first_throws_through() {
    // Four members; the second and the third carry flashbangs: the second throws, the third opens
    let at = [0.0, 0.0, 60.0];
    let (mut sim, mut squad) = two_teams(0, 4, (-200.0, -250.0), &[Step::GrenadeRoom { grenade: Grenade::Flashbang, n: -1, at }]);
    add_wide_door(&mut sim, 100.0);
    let slots: Vec<usize> = squad.others[0].members.iter().map(|m| m.slot).collect();
    carry(&mut sim, slots[1], GrenadeDef::flashbang(), 2);
    carry(&mut sim, slots[2], GrenadeDef::flashbang(), 2);
    let (thrower, opener) = (slots[1], slots[2]);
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
    for (k, p) in at_open.iter().enumerate() {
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
    for l in logs(&all).iter().filter(|l| l.contains("flashbang flashed player")) {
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

/// A gun from the kit files, when the data is here
fn kit_gun(file: &str) -> Option<Rc<crate::weapon::Weapon>> {
    crate::weapon::read(Path::new(&format!("data/kit/{file}"))).ok().map(Rc::new)
}

#[test]
fn a_breach_with_no_charge_has_the_member_with_a_shotgun_shoot_the_lock_open() {
    let Some(shotgun) = kit_gun("pw_shotgun.wpn") else { return };
    let (mut sim, mut squad) = two_teams(0, 3, (-300.0, -300.0), &[Step::BreachDoor { at: [0.0, 0.0, 100.0], n: -1 }]);
    add_wide_door(&mut sim, 100.0);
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
    assert!(near <= room::SHOOT_REACH + 40.0, "from within 65 of the door: {near}");
    assert!(sim.door_states[0].open >= 1.0);
    assert!(told(&squad).contains(&("BreachDoor".to_string(), "done")));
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
    squad.team.queue.push_front(Queued { step: mv(50.0, 50.0), order: true });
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
        (Command::TeamSniperControl, Line::SnipersHold, "SNIPERS HOLD"),
        (Command::TeamSniperControl, Line::SnipersFire, "SNIPERS FIRE"),
        (Command::TeamHoldControl, Line::Ack, "HOLD CONTROL: ON"),
        (Command::TeamHoldControl, Line::Ack, "HOLD CONTROL: OFF"),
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
    assert!(!squad.hold_control() && !squad.snipers_hold());
    squad.command(&mut sim, HUMAN, Command::TeamHoldControl);
    squad.command(&mut sim, HUMAN, Command::TeamSniperControl);
    assert!(squad.hold_control() && squad.snipers_hold());
    squad.command(&mut sim, HUMAN, Command::TeamSniperControl);
    assert!(squad.hold_control() && !squad.snipers_hold());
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
    squad.team.queue.push_front(Queued { step: Step::Defend { at: [9.0; 3], code: 0 }, order: true });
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
    let mut line = TeamLine { number: 3, player: false, up: 2, total: 2, step: "hold".into(), action: "HOLDING".into(), caption: None, mode: RoeMode::Engage, speed: RoeSpeed::Normal, left: 0, at: None };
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
    let line = TeamLine { number: 1, player: false, up: 2, total: 2, step: "MoveTo".into(), action: "ESCORTING".into(), caption: None, mode: RoeMode::Escort, speed: RoeSpeed::Normal, left: 0, at: None };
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
    let mut line = TeamLine { number: 3, player: false, up: 2, total: 2, step: "hold".into(), action: "HOLDING".into(), caption: None, mode: RoeMode::Engage, speed: RoeSpeed::Normal, left: 0, at: None };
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
    // Whole before, alive after, out of god mode: a close call, clos1 or clos2 one time in five
    // (rr's first-hit roll), never a wound line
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
    let Some((mut sim, mut squad)) = cl01_at_the_106_door() else { return };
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
    for p in &w.at_open {
        assert!(d.depth(*p) < 0.0 && d.across(*p).abs() > d.width * 0.5, "a member stands beside the doorway on the team's side: across {:.0}, out {:.0}", d.across(*p), -d.depth(*p));
    }
    assert_eq!(w.crouched_at_open, 0, "the stack stands, as the original's does");
    let thrower = info.iter().find_map(|l| l.split("thrower slot ").nth(1)?.split(',').next()?.parse::<usize>().ok()).expect("a thrower");
    let opener = info.iter().find_map(|l| l.split("opener slot ").nth(1)?.split(',').next()?.parse::<usize>().ok()).expect("an opener");
    let across = |slot: usize| d.across(w.at_open[slots.iter().position(|&s| s == slot).unwrap()]);
    assert!(thrower == opener || across(thrower) * across(opener) < 0.0, "the opener and the thrower are on both sides of the doorway");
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
    let Some((mut sim, mut squad)) = cl01_at_the_106_door() else { return };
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
    // The room steps ask `released`: as the original, a code in its window or since the team set out
    assert!(Squad::released(&codes, 0, 12.0, 11.0, 5.0, true));
    assert!(Squad::released(&codes, 0, 40.0, 39.0, 5.0, true));
    assert!(!Squad::released(&codes, 0, 40.0, 39.0, 20.0, true));
    assert!(Squad::released(&codes, -1, 40.0, 39.0, 20.0, true));
    // Off: only a code given after the step began to wait
    assert!(!Squad::released(&codes, 0, 12.0, 11.0, 5.0, false));
    assert!(Squad::released(&codes, 0, 12.0, 9.0, 5.0, false));
}

/// A team that walks the long way round to a wait on Alpha: more than five seconds at the cautious pace
fn far_wait(original: bool, steps: &[Step]) -> (Sim, Squad) {
    let (mut sim, squad) = two_teams(0, 1, (-300.0, -200.0), steps);
    sim.plan_execution = original;
    (sim, squad)
}

const LONG_WAY: [Step; 6] = [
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
fn a_code_given_on_the_teams_way_to_its_wait_releases_it_when_it_comes() {
    let (mut sim, mut squad) = far_wait(true, &LONG_WAY);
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
    let steps = [Step::Speed(RoeSpeed::Cautious), Step::MoveTo { at: [-300.0, 0.0, 100.0], flag: 0 }, Step::WaitFor { code: 0 },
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
    squad.team.cur = Some(Running::new(Queued { step: Step::ClearRoom { at: [300.0, 0.0, 300.0] }, order: true }, sim.time));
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
    let order = Queued { step: Step::ClearRoom { at: [500.0, 0.0, 500.0] }, order: true };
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
fn room_radio_watching_another_team_does_not_tune_its_radio() {
    let (mut sim, mut squad) = clear_course();
    let mut other = squad.sibling();
    let other_slot = other.raise_team(&mut sim, &[[-350.0, 0.0, 125.0]], 0.0)[0];
    other.set_plan(1, &[Step::ClearRoom { at: [-265.0, 0.0, 125.0] }], false);
    squad.add_team(other);
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    let heard = clear_calls(&mut sim, &mut squad, other_slot, 25.0);
    assert!(!heard.contains(&other_slot));
    assert_eq!(heard.len(), 4, "{:?}", told(&squad));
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
    assert!(sees_clear_threat(&team.members, &sim, HUMAN));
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
        let mut r = Running::new(Queued { step: mv(400.0, 400.0), order: false }, sim.time);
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
    assert!(sees_clear_threat(&team.members, &sim, HUMAN));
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
            done_sound: None,
        });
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
    let grid = Grid { min: [-500.0, -500.0], max: [500.0, 500.0], cells: [1, 1], cover: vec![vec![]], walls: vec![vec![0, 1, 2]] };
    let area = Area { name: "a".into(), bounds: [-500.0, -10.0, -500.0, 500.0, 300.0, 500.0], levels: vec![1.0], nodes: vec![], links: vec![], floor_tris: vec![0, 1], cover: vec![], grid };
    sim.sht = Some(Sht { rooms: vec![Room { name: "1".into(), floor_tris, walls, areas: vec![area], floors: vec![], bounds: [-500.0, -10.0, -500.0, 500.0, 300.0, 500.0] }], links: vec![] });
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

#[test]
fn clear_entry_ends_at_clear_limit_when_a_member_never_calls_clear() {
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
    // Run past CLEAR_LIMIT (15 s): clear_entry must complete instead of deadlocking forever
    for _ in 0..(17.0 / TICK).round() as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
    }
    assert!(sim.cleared_rooms.contains(&2), "clear_entry should finish at CLEAR_LIMIT instead of deadlocking forever: {:?}", told(&squad));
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
            done_sound: None,
        });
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

// With the original's plan rules the leader walks to his last point, not to 90 short of it
#[test]
fn a_leader_comes_within_5_of_the_last_point() {
    let to = [-300.0, 0.0, 250.0];
    let (mut sim, mut squad) = two_teams(0, 1, (-300.0, -200.0), &[mv(to[0], to[2])]);
    sim.plan_execution = true;
    go(&mut sim, &mut squad, 15.0);
    assert!(told(&squad).contains(&("MoveTo".to_string(), "done")), "{:?}", told(&squad));
    assert!(flat(lead(&sim, &squad.others[0]), to) <= 5.0 + 1.0, "{:?}", lead(&sim, &squad.others[0]));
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
    assert!(flat(lead(&sim, &squad.others[0]), to) <= 5.0 + 1.0, "{:?}", lead(&sim, &squad.others[0]));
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
