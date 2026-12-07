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

/// A team holds a post until the code that releases it, and when the step names none, for a while
fn post_holds(step: Step, code: i32, dwell: f32) {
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
        go(&mut sim, &mut squad, dwell - 1.0);
        assert_eq!(squad.others[0].team.current(), Some(&step), "released early");
        go(&mut sim, &mut squad, 2.0);
        assert!(squad.others[0].team.current().is_none(), "no code, and still held after {dwell} s");
    }
}

#[test]
fn a_cover_post_is_held_facing_what_it_covers_until_its_code_or_a_while() {
    let step = |code| Step::Cover { at: [-200.0, 0.0, 100.0], watch: [300.0, 0.0, 100.0], code };
    post_holds(step(1), 1, 0.0);
    post_holds(step(-1), -1, COVER_DWELL);
    let (mut sim, mut squad) = two_teams(0, 2, (-300.0, -200.0), &[step(2)]);
    go(&mut sim, &mut squad, 9.0);
    let face = squad.others[0].members[0].gunner.facing().0;
    let want = yaw_of(sub([300.0, 0.0, 100.0], lead(&sim, &squad.others[0])));
    assert!(angle_between(face, want).abs() < 35.0, "faces {face}, not {want}");
}

#[test]
fn a_defend_post_is_held_until_its_code_or_a_while() {
    let step = |code| Step::Defend { at: [-200.0, 0.0, 100.0], code };
    post_holds(step(0), 0, 0.0);
    post_holds(step(-1), -1, DEFEND_DWELL);
}

#[test]
fn a_snipe_post_is_held_and_it_engages_a_terrorist_at_the_target() {
    let step = |code| Step::Snipe { at: [-200.0, 0.0, 100.0], target: [300.0, 0.0, 100.0], code };
    post_holds(step(3), 3, 0.0);
    post_holds(step(-1), -1, SNIPE_DWELL);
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
    assert_eq!(squad.cycle_speed(0.99), "Wait", "the one hold-off is for both");
    assert_eq!(squad.mode(), RoeMode::SilentEngage);
    assert_eq!(squad.cycle_mode(1.0), "Mode: RECON");
    assert_eq!(squad.cycle_mode(2.0), "Mode: ESCORT");
    assert_eq!(squad.cycle_mode(3.0), "Mode: ASSAULT");
    assert_eq!(squad.cycle_speed(4.0), "Speed: CAUTIOUS");
    assert_eq!(squad.cycle_speed(5.0), "Speed: BLITZ");
    assert_eq!(squad.cycle_speed(6.0), "Speed: NORMAL");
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
fn a_skip_while_the_team_follows_the_player_tells_the_hud_and_leaves_the_plan() {
    let (mut sim, mut squad) = room(0);
    squad.set_plan(0, &[mv(0.0, 200.0), mv(100.0, 200.0)], true);
    assert_eq!(squad.team.skips, 0);
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSkip), "Waypoint skipped");
    assert_eq!((squad.team.skips, squad.team.queue.len()), (1, 2));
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
    assert_eq!(said[0].speaker, leader);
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
fn cl01_plan() -> Option<(Sim, Squad, crate::plan::Start)> {
    let (mut sim, _) = level("cl01")?;
    let plan = crate::plan::read(Path::new("data/plan/cl01_hrc.pln")).ok()?;
    let start = plan.start()?;
    sim.npcs.retain(|n| n.mind.is_none());
    let spot = |p: V3| [p[0], sim.world.ground_at(p[0], p[2], p[1] + 100.0).unwrap_or(p[1]), p[2]];
    let starts: Vec<V3> = start.teams.iter().map(|t| spot(t.at)).collect();
    let me = spot(start.spots()[start.place]);
    sim.players[HUMAN].player = Player::new(me);
    let mut squad = Squad::new(Some(Navigation::for_squad_from(&sim, "data/map/cl01/cl01.map", &starts)));
    let others: Vec<V3> = start.spots().into_iter().enumerate().filter(|(k, _)| *k != start.place).map(|(_, p)| p).collect();
    squad.enlist_at(&mut sim, HUMAN, &others, start.mates.len());
    let own = start.teams.iter().find(|t| t.number == start.team)?;
    squad.set_plan(own.number, &own.orders, true);
    for plan in start.teams.iter().filter(|t| t.number != start.team) {
        let mut team = squad.sibling();
        team.raise_team(&mut sim, &plan.spots(), plan.yaw);
        team.set_plan(plan.number, &plan.orders, false);
        squad.add_team(team);
    }
    Some((sim, squad, start))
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
fn a_room_order_with_no_flashbang_on_the_team_is_refused_and_not_queued() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    // The default loadout is frag grenades only
    let (text, said, word, queued, why) = ordered(&mut sim, &mut squad, Command::TeamFlash, floor_ahead());
    assert_eq!((text, said, word.as_deref(), queued), ("No flashbangs", vec![Line::Cant], Some("NO FLASHBANGS"), 0));
    assert_eq!(why, "no teammate carries a flashbang");
    assert!(squad.events.iter().any(|e| matches!(e, AiEvent::Order { refused: true, order: "teamflash", .. })));
    // One member carries one: queued, and the order's own line
    let slot = squad.members[1].slot;
    carry(&mut sim, slot, GrenadeDef::flashbang(), 1);
    let (text, said, word, queued, _) = ordered(&mut sim, &mut squad, Command::TeamFlash, floor_ahead());
    assert_eq!((text, said, word.as_deref(), queued), ("Team: Flashbang Room", vec![Line::Flash], Some("FLASHBANG ROOM"), 1));
}

#[test]
fn a_frag_order_with_no_frag_on_the_team_is_refused_and_not_queued() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    for m in 0..squad.members.len() {
        let slot = squad.members[m].slot;
        carry(&mut sim, slot, GrenadeDef::flashbang(), 2);
    }
    let (text, said, word, queued, why) = ordered(&mut sim, &mut squad, Command::TeamFrag, floor_ahead());
    assert_eq!((text, said, word.as_deref(), queued), ("No frags", vec![Line::Cant], Some("NO FRAGS"), 0));
    assert_eq!(why, "no teammate carries a frag grenade");
    let slot = squad.members[0].slot;
    carry(&mut sim, slot, GrenadeDef::frag(), 1);
    let (text, said, word, queued, _) = ordered(&mut sim, &mut squad, Command::TeamFrag, floor_ahead());
    assert_eq!((text, said, word.as_deref(), queued), ("Team: Frag Room", vec![Line::Frag], Some("FRAG ROOM"), 1));
}

#[test]
fn a_carrier_who_has_thrown_the_last_one_counts_as_none() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    let slot = squad.members[0].slot;
    carry(&mut sim, slot, GrenadeDef::flashbang(), 1);
    assert_eq!(ordered(&mut sim, &mut squad, Command::TeamFlash, floor_ahead()).0, "Team: Flashbang Room");
    // Thrown: the count in hand is what is left
    sim.players[slot].grenades_left = 0;
    assert_eq!(ordered(&mut sim, &mut squad, Command::TeamFlash, floor_ahead()).0, "No flashbangs");
    // The same for the default frag loadout
    for m in 0..squad.members.len() {
        let s = squad.members[m].slot;
        sim.players[s].equip(&[]);
        sim.players[s].grenades_left = 0;
    }
    assert_eq!(ordered(&mut sim, &mut squad, Command::TeamFrag, floor_ahead()).0, "No frags");
    // And a dead carrier does not count
    let other = squad.members[1].slot;
    carry(&mut sim, other, GrenadeDef::flashbang(), 1);
    sim.god = false;
    sim.strike_dead(other);
    sim.players[slot].grenades_left = 0;
    assert_eq!(ordered(&mut sim, &mut squad, Command::TeamFlash, floor_ahead()).0, "No flashbangs");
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
    // The player says it (stat), then red waits for the go code, then green is in position: the
    // player's own team does not answer itself
    assert_eq!(kinds(&said), [(Line::Status, None), (Line::Kind(voice::K_RED), Some(Line::Kind(voice::K_WAITING))), (Line::Kind(voice::K_GREEN), Some(Line::Kind(voice::K_IN_POSITION)))]);
    assert_eq!(said[0].speaker, HUMAN);
    assert_eq!(said[1].speaker, squad.others[0].members[0].slot, "the team's leader speaks");
    assert_eq!(said[2].speaker, squad.others[1].members[0].slot);
    assert!(said.iter().all(|s| s.due == 0.0), "they are lined up by the radio, not by the clock");
    // A team with no one up says nothing
    for slot in squad.others[1].members.iter().map(|m| m.slot).collect::<Vec<_>>() {
        sim.players[slot].hp = 0.0;
        sim.players[slot].respawn_at = Some(1e9);
    }
    squad.command(&mut sim, HUMAN, Command::TeamStatus);
    assert_eq!(squad.take_said().len(), 2, "stat and red only");
}

#[test]
fn a_team_holding_says_its_colour_only_and_each_mode_has_its_word() {
    let mut line = TeamLine { number: 3, player: false, up: 2, total: 2, step: "hold".into(), action: "HOLDING".into(), mode: RoeMode::Engage, speed: RoeSpeed::Normal, left: 0, at: None };
    assert_eq!(state_kind(&line), Some(voice::K_HOLDING));
    line.step = "follow".into();
    for (mode, kind) in [(RoeMode::Engage, voice::K_ASSAULTING), (RoeMode::SilentEngage, voice::K_INFILTRATING), (RoeMode::Recon, voice::K_RECON), (RoeMode::Escort, voice::K_ESCORTING)] {
        line.mode = mode;
        assert_eq!(state_kind(&line), Some(kind));
    }
    for (step, kind) in [("Cover", voice::K_COVERING), ("Defend", voice::K_DEFENDING), ("Snipe", voice::K_SNIPING), ("WaitFor", voice::K_WAITING), ("waiting", voice::K_IN_POSITION)] {
        line.step = step.into();
        assert_eq!(state_kind(&line), Some(kind), "{step}");
    }
    line.step = "out".into();
    assert_eq!(state_kind(&line), None);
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
    assert!(squad.take_said().is_empty());
    // The player's bullet: the one hit says it
    let by_me = Some(sim.occupant(HUMAN));
    sim.hurt_player(mate, by_me, 5.0, at, shot(), Cause::Shot, &mut Vec::new());
    squad.call_out(&sim, HUMAN);
    let said = squad.take_said();
    assert_eq!(kinds(&said), [(Line::Kind(voice::K_WATCH), None)]);
    assert_eq!(said[0].speaker, mate, "the one who was hit");
    // His grenade counts too, and a hit on himself does not
    sim.player_hits.clear();
    sim.hurt_player(other, by_me, 5.0, at, Wound::Blast(Facing::Front), Cause::Grenade, &mut Vec::new());
    squad.call_out(&sim, HUMAN);
    assert_eq!(squad.take_said()[0].speaker, other);
    sim.player_hits.clear();
    sim.hurt_player(HUMAN, by_me, 5.0, at, shot(), Cause::Shot, &mut Vec::new());
    squad.call_out(&sim, HUMAN);
    assert!(squad.take_said().is_empty());
    // The next tick forgets the hits
    go(&mut sim, &mut squad, 0.1);
    assert!(sim.player_hits.is_empty());
}

#[test]
fn a_terrorist_down_is_called_by_a_teammate() {
    let (mut sim, mut squad) = room(2);
    squad.set_plan(0, &[], true);
    sim.npcs.push(terrorist_at([300.0, 0.0, 100.0]));
    sim.npcs.push(terrorist_at([320.0, 0.0, 100.0]));
    go(&mut sim, &mut squad, 0.5);
    squad.take_said();
    for _ in 0..2 {
        // One falls, and the call is one of the three tango-down lines, said by the leader
        let i = sim.npcs.iter().position(|n| !n.health.is_dead()).unwrap();
        sim.npcs[i].health.state = crate::combat::NpcState::Dead { motion: "thdu_e2", start: sim.time };
        go(&mut sim, &mut squad, 0.1);
        let said = squad.take_said();
        assert_eq!(said.len(), 1);
        assert!(matches!(said[0].line, Line::Kind(k) if (voice::K_TANGO_DOWN..voice::K_TANGO_DOWN + 3).contains(&k)), "{:?}", said[0].line);
        assert_eq!(said[0].speaker, squad.members[0].slot);
    }
    go(&mut sim, &mut squad, 0.5);
    assert!(squad.take_said().is_empty(), "said once for each");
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
