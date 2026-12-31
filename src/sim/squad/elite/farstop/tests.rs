use super::super::super::{RainbowAi, Squad, Switches};
use super::super::far::tests::{lane, silent_at};
use crate::collision::Player;
use crate::mission::Difficulty;
use crate::plan::{RoeSpeed, Step};
use crate::sim::brain::pinned::HOLD_CAP;
use crate::sim::squad::elite::sense::RAYS;
use crate::sim::squad::elite::Decision;
use crate::sim::squad::Navigation;
use crate::sim::squad::team::leg_way;
use crate::sim::squad::tests::HUMAN;
use crate::sim::tactical::planner::LineQuery;
use crate::sim::{Event, Input, Sim};

type V3 = [f32; 3];

/// A leg of ten metres along the lane, and the terrorist 75 m on from its start: beyond today's 50 m all the way
const LEG_FROM: V3 = [-12000.0, 0.0, 0.0];
const LEG_TO: V3 = [-11000.0, 0.0, 0.0];
const AHEAD: V3 = [-4500.0, 0.0, 0.0];
/// Where the under-fire shots come from, well beyond the at-once range
const AFAR: V3 = [-4500.0, 150.0, 200.0];

/// A gun so wild that no far shot of it has a fair chance
fn wild() -> std::rc::Rc<crate::weapon::Weapon> {
    let mut w = (*super::super::far::tests::gun()).clone();
    let mut gun = w.gun.unwrap_or(crate::sim::aim::MP5K);
    gun.moving = gun.moving.map(|m| m * 40.0);
    w.gun = Some(gun);
    std::rc::Rc::new(w)
}

/// One elite man of another team than the player's (or, `watched`, of the team the player watches) on a plan of
/// `steps`, under the open sky, with one terrorist that sees nothing far ahead
fn planned(watched: bool, steps: &[Step]) -> (Sim, Squad, usize) {
    let (mut sim, mut squad) = lane(usize::from(watched), true);
    sim.difficulty = Difficulty::Easy;
    sim.plan_execution = false;
    let slot;
    if watched {
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        slot = squad.others[0].members()[0].slot;
        squad.others[0].set_plan(0, steps, false);
    } else {
        squad.set_plan(0, &[], true);
        let mut t = squad.sibling();
        assert_eq!(t.raise_team(&mut sim, &[LEG_FROM], 0.0).len(), 1);
        t.set_plan(1, steps, false);
        slot = t.members[0].slot;
        squad.add_team(t);
        sim.players[HUMAN].player = Player::new([-14500.0, 0.0, 300.0]);
    }
    sim.arm(slot, &[(super::super::far::tests::gun(), 3)]);
    sim.players[slot].player = Player { on_ground: true, ..Player::new(LEG_FROM) };
    sim.npcs = vec![silent_at(AHEAD[0] + 14000.0, AHEAD[2])];
    squad.set_ai(RainbowAi::Elite, 3);
    (sim, squad, slot)
}

fn leg() -> Vec<Step> {
    vec![Step::MoveTo { at: LEG_TO, flag: 0 }]
}

struct Run {
    /// For each tick: the time since the start, how far he went, whether he crouched
    ticks: Vec<(f32, f32, bool)>,
}

impl Run {
    /// The longest stretch he did not move, short of the leg's end
    fn still(&self) -> f32 {
        let (mut since, mut most, mut way) = (None, 0.0f32, 0.0);
        for &(t, step, _) in &self.ticks {
            way += step;
            if way > LEG_TO[0] - LEG_FROM[0] - 120.0 {
                break;
            }
            if step < 0.5 {
                most = most.max(t - *since.get_or_insert(t));
            } else {
                since = None;
            }
        }
        most
    }
}

/// `seconds` of play, the terrorist kept on his feet, `each` doing what it will before each tick
fn play(sim: &mut Sim, squad: &mut Squad, slot: usize, seconds: f32, mut each: impl FnMut(f32, &mut Sim, &mut Squad)) -> Run {
    let (start, mut last) = (sim.time, sim.players[slot].player.pos);
    let mut ticks = Vec::new();
    while sim.time - start < seconds {
        each(sim.time - start, sim, squad);
        squad.tick(sim, HUMAN, Input::default());
        let p = &sim.players[slot].player;
        ticks.push((sim.time - start, crate::sim::squad::flat(last, p.pos), p.crouched));
        last = p.pos;
    }
    Run { ticks }
}

fn keep_up(_: f32, sim: &mut Sim, _: &mut Squad) {
    if let Some(n) = sim.npcs.first_mut() {
        n.health.hp = f32::MAX;
    }
}

/// The far stop's lines in the log: (seconds, what)
fn stops(squad: &Squad) -> Vec<(f32, String)> {
    squad
        .events
        .iter()
        .chain(squad.others.iter().flat_map(|t| t.events.iter()))
        .map(|e| e.to_json())
        .filter(|l| l.contains("\"far_stop\""))
        .map(|l| {
            let part = |key: &str| l.split(&format!("\"{key}\":")).nth(1).unwrap().split([',', '}']).next().unwrap().trim_matches('"').to_string();
            (part("t").parse().unwrap(), part("what"))
        })
        .collect()
}

fn whats(squad: &Squad) -> Vec<String> {
    stops(squad).into_iter().map(|s| s.1).collect()
}

fn leg_done(squad: &Squad) -> bool {
    squad.others[0].team.current().is_none()
}

#[test]
fn a_team_on_its_plan_stops_for_a_far_contact_and_then_finishes_the_leg_at_the_same_point() {
    for watched in [false, true] {
        let (mut sim, mut squad, slot) = planned(watched, &leg());
        let run = play(&mut sim, &mut squad, slot, 40.0, keep_up);
        let still = run.still();
        assert!(still > 3.0 && still <= HOLD_CAP + 1.0, "watched {watched}: held {still} s, {:?}", whats(&squad));
        assert_eq!(whats(&squad).first().map(String::as_str), Some("start"), "watched {watched}");
        assert!(run.ticks.iter().filter(|r| r.0 > 2.0 && r.0 < 4.0).all(|r| r.1 < 0.5 && r.2), "watched {watched}: not low and still");
        let x = sim.players[slot].player.pos[0];
        assert!((x - LEG_TO[0]).abs() < 150.0 && leg_done(&squad), "watched {watched}: at {x}");
    }
}

#[test]
fn a_go_code_given_while_stopped_is_obeyed_and_no_point_is_skipped() {
    let on = [LEG_TO[0] + 500.0, 0.0, 0.0];
    let plan = [Step::MoveTo { at: LEG_TO, flag: 0 }, Step::WaitFor { code: 0 }, Step::MoveTo { at: on, flag: 0 }];
    let (mut sim, mut squad, slot) = planned(false, &plan);
    play(&mut sim, &mut squad, slot, 4.0, keep_up);
    assert!(squad.others[0].held_by_fire(), "not stopped: {:?}", whats(&squad));
    squad.give_go_code(&sim, 0);
    let mut furthest_before = 0.0f32;
    play(&mut sim, &mut squad, slot, 45.0, |t, sim, sq| {
        keep_up(t, sim, sq);
        furthest_before = furthest_before.max(sim.players[slot].player.pos[0]);
    });
    assert!(furthest_before > on[0] - 150.0, "got to {furthest_before}");
    assert_eq!(squad.others[0].team.finished, 3);
}

#[test]
fn the_players_order_ends_the_stop_at_once() {
    let (mut sim, mut squad, slot) = planned(false, &leg());
    play(&mut sim, &mut squad, slot, 3.0, keep_up);
    assert!(squad.others[0].held_by_fire(), "not stopped");
    squad.others[0].push_front(Step::MoveTo { at: LEG_TO, flag: 0 });
    let run = play(&mut sim, &mut squad, slot, 2.0, keep_up);
    assert!(run.ticks.iter().skip(15).any(|r| r.1 > 0.5), "he stays");
    assert_eq!(whats(&squad).last().map(String::as_str), Some("order"));
}

#[test]
fn a_team_at_blitz_keeps_moving() {
    let (mut sim, mut squad, slot) = planned(false, &leg());
    squad.others[0].team.speed = RoeSpeed::Blitz;
    let run = play(&mut sim, &mut squad, slot, 8.0, keep_up);
    assert!(run.still() < 1.0 && stops(&squad).is_empty(), "held {} s", run.still());
}

/// A round from `AFAR` past the man's head
fn shot_at(sim: &Sim, squad: &mut Squad, slot: usize) {
    let eye = sim.eye(slot);
    let d = [eye[0] - AFAR[0], eye[1] - AFAR[1], eye[2] - AFAR[2]];
    let l = d.iter().map(|x| x * x).sum::<f32>().sqrt();
    let shot = Event::CharacterShot { npc: 0, start: AFAR, end: [eye[0] + d[0] / l * 300.0, eye[1] + d[1] / l * 300.0, eye[2] + d[2] / l * 300.0] };
    squad.others[0].elite_after_tick(sim, usize::MAX, &[shot], &Default::default());
}

#[test]
fn the_stop_and_the_hold_under_fire_share_the_twenty_seconds() {
    let (mut sim, mut squad, slot) = planned(false, &leg());
    let mut next = 0.5;
    let run = play(&mut sim, &mut squad, slot, 45.0, |t, sim, sq| {
        keep_up(t, sim, sq);
        if t >= next {
            next += 1.0;
            if t < 18.0 {
                shot_at(sim, sq, slot);
            }
        }
    });
    assert_eq!(whats(&squad).first().map(String::as_str), Some("start"), "no far stop started");
    assert!(run.still() <= HOLD_CAP + 1.0, "held {} s", run.still());
}

#[test]
fn the_same_terrorist_stops_the_same_leg_only_once_and_another_may_stop_it() {
    let (mut sim, mut squad, slot) = planned(false, &[Step::MoveTo { at: [-7000.0, 0.0, 0.0], flag: 0 }]);
    // (as the plan is walked in play, where no clock gives a leg up)
    sim.plan_execution = true;
    // The man is put back before he gets far, so that the leg lasts; the terrorist stays as far ahead of him, and is
    // out of sight from 3 s to 9 s: the stop ends as lost
    let again = |sim: &mut Sim| {
        if sim.players[slot].player.pos[0] > -10000.0 {
            sim.players[slot].player.pos[0] = -12000.0;
        }
    };
    play(&mut sim, &mut squad, slot, 45.0, |t, sim, sq| {
        keep_up(t, sim, sq);
        again(sim);
        sim.npcs[0].pos[0] = sim.players[slot].player.pos[0] + 7500.0;
        sim.npcs[0].pos[2] = if (3.0..9.0).contains(&t) { 60000.0 } else { AHEAD[2] };
    });
    let s = stops(&squad);
    assert_eq!(s.iter().filter(|s| s.1 == "start").count(), 1, "{s:?}");
    assert!(!leg_done(&squad), "the leg is over: nothing shown");
    sim.npcs.push(silent_at(0.0, 100.0));
    sim.npcs[0].pos[2] = 60000.0;
    play(&mut sim, &mut squad, slot, 3.0, |_, sim, _| {
        again(sim);
        sim.npcs[1].health.hp = f32::MAX;
        sim.npcs[1].pos[0] = sim.players[slot].player.pos[0] + 7500.0;
    });
    assert_eq!(stops(&squad).iter().filter(|s| s.1 == "start").count(), 2, "{:?}", stops(&squad));
}

#[test]
fn the_stop_ends_when_he_is_down_and_when_he_is_lost() {
    for (what, down) in [("down", true), ("lost", false)] {
        let (mut sim, mut squad, slot) = planned(false, &leg());
        play(&mut sim, &mut squad, slot, 3.0, keep_up);
        let run = play(&mut sim, &mut squad, slot, 8.0, |_, sim, _| {
            if down {
                sim.npcs.clear();
            } else {
                sim.npcs[0].pos[2] = 60000.0;
            }
        });
        let s = stops(&squad);
        assert_eq!(s.last().map(|s| s.1.as_str()), Some(what), "{s:?}");
        assert!(run.ticks.iter().rev().take(30).any(|r| r.1 > 0.5) || leg_done(&squad), "{what}: the leg does not go on");
    }
}

#[test]
fn with_no_fair_shot_the_team_leaves_the_line_and_the_stop_ends_after_eight_seconds() {
    let (mut sim, mut squad, slot) = planned(false, &leg());
    sim.arm(slot, &[(wild(), 3)]);
    play(&mut sim, &mut squad, slot, 14.0, keep_up);
    let s = stops(&squad);
    let words: Vec<&str> = s.iter().map(|s| s.1.as_str()).collect();
    assert_eq!(&words[..3], ["start", "leave", "no_shot"], "{s:?}");
    assert!((s[2].0 - s[0].0 - 8.0).abs() < 0.2, "{s:?}");
    // With a gun that can reach him the team does not leave
    let (mut sim, mut squad, slot) = planned(false, &leg());
    play(&mut sim, &mut squad, slot, 6.0, keep_up);
    assert!(!whats(&squad).contains(&"leave".to_string()), "{:?}", whats(&squad));
}

#[test]
fn nothing_changes_with_the_part_off_or_under_the_original() {
    let (mut sim, mut squad, slot) = planned(false, &leg());
    squad.set_switches(Switches::parse("farstop").unwrap());
    let run = play(&mut sim, &mut squad, slot, 8.0, keep_up);
    assert!(run.still() < 1.0 && stops(&squad).is_empty(), "off: held {} s", run.still());
    let (mut sim, mut squad, slot) = planned(false, &leg());
    squad.set_ai(RainbowAi::Original, 3);
    play(&mut sim, &mut squad, slot, 8.0, keep_up);
    assert!(stops(&squad).is_empty(), "original");
}

/// A team of two on `steps`, the second man behind the first, stopped for the far terrorist
fn pair(steps: &[Step]) -> (Sim, Squad, [usize; 2]) {
    let (mut sim, mut squad) = lane(0, true);
    sim.difficulty = Difficulty::Easy;
    sim.plan_execution = true;
    squad.set_plan(0, &[], true);
    let mut t = squad.sibling();
    assert_eq!(t.raise_team(&mut sim, &[LEG_FROM, [LEG_FROM[0] - 90.0, 0.0, 120.0]], 0.0).len(), 2);
    t.set_plan(1, steps, false);
    let slots = [t.members[0].slot, t.members[1].slot];
    squad.add_team(t);
    sim.players[HUMAN].player = Player::new([-14500.0, 0.0, 300.0]);
    for (k, &slot) in slots.iter().enumerate() {
        sim.arm(slot, &[(super::super::far::tests::gun(), 3)]);
        sim.players[slot].player = Player { on_ground: true, ..Player::new([LEG_FROM[0] - 90.0 * k as f32, 0.0, 120.0 * k as f32]) };
    }
    sim.npcs = vec![silent_at(AHEAD[0] + 14000.0, AHEAD[2])];
    squad.set_ai(RainbowAi::Elite, 3);
    (sim, squad, slots)
}

#[test]
fn a_retreat_out_of_the_line_never_finishes_a_waypoint() {
    let (mut sim, mut squad, slot) = planned(false, &leg());
    sim.plan_execution = true;
    play(&mut sim, &mut squad, slot, 3.0, keep_up);
    assert!(squad.others[0].held_by_fire(), "not stopped");
    // Just short of the point, going back from it
    sim.players[slot].player.pos = [LEG_TO[0] - 25.0, 0.0, 0.0];
    let mind = &mut squad.others[0].elite.as_mut().unwrap().minds[0];
    mind.pinned.away.asked = true;
    mind.pinned.away.path = vec![[LEG_TO[0] - 500.0, 0.0, 0.0]];
    play(&mut sim, &mut squad, slot, 1.0, keep_up);
    assert!(sim.players[slot].player.pos[0] < LEG_TO[0] - 100.0, "he did not go back");
    assert_eq!(squad.others[0].team.finished, 0, "the point counted while he left it");
}

#[test]
fn the_point_itself_is_reached_after_the_stop() {
    for watched in [false, true] {
        let (mut sim, mut squad, slot) = planned(watched, &leg());
        sim.plan_execution = true;
        let mut nearest = f32::INFINITY;
        play(&mut sim, &mut squad, slot, 40.0, |t, sim, sq| {
            keep_up(t, sim, sq);
            nearest = nearest.min(crate::sim::squad::flat(sim.players[slot].player.pos, LEG_TO));
        });
        assert_eq!(whats(&squad).first().map(String::as_str), Some("start"), "watched {watched}");
        assert!(nearest < crate::sim::squad::team::LEG_NEAR + 1.0, "watched {watched}: came no nearer than {nearest}");
        assert_eq!(squad.others[0].team.finished, 1, "watched {watched}");
    }
}

#[test]
fn no_stop_starts_on_a_ladder_or_a_climb_and_the_leg_goes_on() {
    let (mut sim, mut squad, slot) = planned(false, &leg());
    play(&mut sim, &mut squad, slot, 2.5, |t, sim, sq| {
        keep_up(t, sim, sq);
        let at = sim.players[slot].player.pos;
        sim.players[slot].climbing = Some(crate::sim::Climb { from: at, to: at, start: sim.time, ledge: None });
    });
    assert!(stops(&squad).is_empty(), "{:?}", stops(&squad));
    sim.players[slot].climbing = None;
    play(&mut sim, &mut squad, slot, 2.0, keep_up);
    assert_eq!(whats(&squad).first().map(String::as_str), Some("start"), "clear, and no stop");
}

#[test]
fn stairs_and_a_doorways_funnel_are_no_place_to_stop() {
    use super::{in_passage, on_stairs};
    // A stair rising along x, a flat floor, a curb beside the man, a wall beside him
    assert!(on_stairs(30.0, 40.0, |x, _| Some((x / 40.0).floor() * 20.0 + 10.0)));
    assert!(!on_stairs(30.0, 40.0, |_, _| Some(0.0)));
    assert!(!on_stairs(30.0, 40.0, |x, _| Some(if x > 30.0 { 20.0 } else { 0.0 })));
    assert!(!on_stairs(30.0, 40.0, |x, _| Some(if x > 30.0 { 200.0 } else if x < -30.0 { -200.0 } else { 0.0 })));
    let door = crate::sim::tactical::doorway::Doorway::new([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], 120.0).unwrap();
    assert!(in_passage(std::iter::once(&door), [0.0, 0.0, 0.0]));
    assert!(!in_passage(std::iter::once(&door), [300.0, 0.0, 300.0]));
    assert!(!in_passage(std::iter::once(&door), [0.0, 400.0, 0.0]), "the floor above");
}

#[test]
fn a_stop_leaves_a_doorway_clearance_alone() {
    let (mut sim, mut squad, slot) = planned(false, &leg());
    play(&mut sim, &mut squad, slot, 3.0, keep_up);
    assert!(squad.others[0].held_by_fire(), "not stopped");
    let t = &mut squad.others[0];
    let spot = [LEG_FROM[0] + 200.0, 0.0, 0.0];
    t.elite.as_mut().unwrap().minds[0].moving.guard = Some(spot);
    let mut decisions = vec![Decision::default()];
    (decisions[0].goal, decisions[0].stop) = (Some(spot), false);
    crate::sim::squad::elite::pinned::apply(t, &sim, &mut decisions);
    assert_eq!((decisions[0].goal, decisions[0].stop), (Some(spot), false));
}

#[test]
fn the_leader_down_and_no_eyes_left_ends_the_stop_at_once_and_the_next_man_walks_the_leg() {
    let (mut sim, mut squad, [first, second]) = pair(&leg());
    play(&mut sim, &mut squad, first, 3.0, keep_up);
    assert!(squad.others[0].held_by_fire(), "not stopped: {:?}", whats(&squad));
    let at = sim.time;
    sim.players[first].hp = 0.0;
    sim.npcs[0].pos[2] = 60000.0;
    play(&mut sim, &mut squad, second, 0.5, keep_up);
    let s = stops(&squad);
    assert_eq!(s.last().map(|s| s.1.as_str()), Some("no_eyes"), "{s:?}");
    // (his line is as last looked along: a tenth of a second at the most)
    assert!(s.last().unwrap().0 < at + 0.15, "{s:?}");
    // The new leader takes the leg up and walks it to its point
    play(&mut sim, &mut squad, second, 30.0, keep_up);
    assert_eq!(squad.others[0].team.finished, 1, "at {:?}", sim.players[second].player.pos);
}

#[test]
fn a_takeover_drops_the_questions_waiting_to_ask_them_again() {
    let (mut sim, mut squad, slot) = planned(false, &leg());
    play(&mut sim, &mut squad, slot, 3.0, keep_up);
    let t = &mut squad.others[0];
    let id = t.lines.ask(LineQuery::Cover { near: LEG_FROM, within: 100.0, threats: vec![AHEAD], k: 4 });
    let mind = &mut t.elite.as_mut().unwrap().minds[0];
    (mind.pinned.away.asked, mind.pinned.away.ask) = (true, Some(id));
    let mut other = squad.sibling();
    other.swap_team(&mut squad.others[0]);
    let away = &other.elite.as_ref().unwrap().minds[0].pinned.away;
    assert_eq!((away.asked, away.ask), (false, None));
}

#[test]
fn a_man_with_no_rounds_or_a_hostage_in_the_line_has_no_fair_shot() {
    for hostage in [false, true] {
        let (mut sim, mut squad, slot) = planned(false, &leg());
        if hostage {
            let mut n = silent_at(3000.0, 0.0);
            n.mind = None;
            sim.npcs.push(n);
            sim.npcs[1].pos = [LEG_FROM[0] + 400.0, sim.npcs[1].pos[1], 400.0 * (AHEAD[2] / (AHEAD[0] - LEG_FROM[0]))];
        }
        play(&mut sim, &mut squad, slot, 3.0, |t, sim, sq| {
            keep_up(t, sim, sq);
            if !hostage {
                (sim.players[slot].ammo, sim.players[slot].reserve) = (0, 0);
            }
        });
        assert_eq!(&whats(&squad)[..2], ["start", "leave"], "hostage {hostage}");
    }
}

#[test]
fn only_a_round_that_left_the_gun_keeps_the_stop_going() {
    let (mut sim, mut squad, slot) = planned(false, &leg());
    // He wishes to fire, and his gun never lets a round off
    play(&mut sim, &mut squad, slot, 12.0, |t, sim, sq| {
        keep_up(t, sim, sq);
        sim.players[slot].reload_until = Some(sim.time + 60.0);
    });
    let s = stops(&squad);
    let ended = s.iter().find(|s| s.1 == "no_shot").unwrap_or_else(|| panic!("{s:?}"));
    assert!((ended.0 - s[0].0 - 8.0).abs() < 0.2, "{s:?}");
}

#[test]
fn a_team_that_has_fired_leaves_the_line_when_its_chance_is_gone() {
    let (mut sim, mut squad, slot) = planned(false, &leg());
    play(&mut sim, &mut squad, slot, 5.0, keep_up);
    assert_eq!(whats(&squad), ["start"], "no stop, or it left at once");
    assert!(sim.players[slot].ammo < 30, "nothing fired");
    (sim.players[slot].ammo, sim.players[slot].reserve) = (0, 0);
    play(&mut sim, &mut squad, slot, 1.0, keep_up);
    assert_eq!(whats(&squad), ["start", "leave"]);
}

#[test]
fn turning_reach_off_clears_the_far_contacts() {
    let (mut sim, mut squad, slot) = planned(false, &leg());
    play(&mut sim, &mut squad, slot, 3.0, keep_up);
    let far = |sq: &Squad| sq.others[0].elite.as_ref().unwrap().minds[0].sense.far.len();
    assert!(far(&squad) > 0, "no far contact");
    squad.set_switches(Switches::parse("reach").unwrap());
    assert_eq!(far(&squad), 0);
    assert!(squad.others[0].members[0].target.is_none(), "the far target is kept");
    let run = play(&mut sim, &mut squad, slot, 3.0, keep_up);
    assert!(run.ticks.iter().any(|r| r.1 > 0.5), "the leg does not go on");
}

#[test]
fn a_team_with_no_fair_shot_moves_into_cover_on_the_castle() {
    let Some((mut sim, spawns)) = crate::sim::squad::tests::level("gr_castle_day") else { return };
    sim.npcs.clear();
    sim.difficulty = Difficulty::Easy;
    let mut squad = Squad::new(Some(Navigation::for_map(&sim, "data/map/gr_castle_day/gr_castle_day.map", None)));
    squad.set_plan(0, &[], true);
    let mut t = squad.sibling();
    assert_eq!(t.raise_team(&mut sim, &[spawns[1]], 0.0).len(), 1);
    let slot = t.members[0].slot;
    let from = sim.players[slot].player.pos;
    // A point to walk to and a terrorist who sees him, on the floor round about
    let round = |d: f32| (0..32).map(move |i| (i as f32 * std::f32::consts::TAU / 32.0).sin_cos()).map(move |(s, c)| [from[0] + s * d, from[1], from[2] + c * d]);
    let floor = |sim: &Sim, p: V3| sim.world.ground_at(p[0], p[2], p[1] + 300.0).map(|g| [p[0], g, p[2]]);
    let goal = round(1500.0).find_map(|p| floor(&sim, p).filter(|&p| leg_way(&sim, from, p).is_some())).expect("somewhere to walk");
    t.set_plan(1, &[Step::MoveTo { at: goal, flag: 0 }], false);
    squad.add_team(t);
    let eye = sim.eye(slot);
    let low = sim.world.params().eye(true);
    let high = sim.world.params().eye(false);
    let foe = [2000.0, 2500.0, 3000.0, 3500.0, 4000.0]
        .into_iter()
        .flat_map(round)
        .find_map(|p| floor(&sim, p).filter(|&p| sim.sees_clear([p[0], p[1] + high, p[2]], eye)))
        .expect("somewhere he is seen from");
    let mut n = silent_at(0.0, 0.0);
    (n.pos, n.floor) = ([foe[0], n.pos[1] - n.floor + foe[1], foe[2]], foe[1]);
    sim.npcs = vec![n];
    sim.arm(slot, &[(wild(), 3)]);
    squad.set_ai(RainbowAi::Elite, 3);
    squad.build_tactical(&sim, HUMAN);
    play(&mut sim, &mut squad, slot, 1.0, keep_up);
    let start = sim.players[slot].player.pos;
    let now = sim.time;
    let st = squad.others[0].elite.as_mut().unwrap();
    st.pin.far.stop = Some(super::Stop { npc: 0, by: slot, lead: slot, since: now, seen_at: now, shot_at: None, leaving: true });
    play(&mut sim, &mut squad, slot, 7.0, keep_up);
    let p = &sim.players[slot].player;
    let at = |up: f32| [p.pos[0], p.pos[1] + up, p.pos[2]];
    let foe_eye = [foe[0], foe[1] + high, foe[2]];
    assert!(crate::sim::squad::flat(start, p.pos) > 50.0, "did not move: {:?}", stops(&squad));
    assert!(!sim.sees_clear(foe_eye, at(low)) || !sim.sees_clear(foe_eye, at(high)), "still in his line at {:?}", p.pos);
}

#[test]
fn a_stopped_teams_far_lines_stay_inside_its_sight_line_budget() {
    let (mut sim, mut squad) = lane(0, true);
    sim.difficulty = Difficulty::Easy;
    sim.plan_execution = true;
    squad.set_plan(0, &[], true);
    let mut t = squad.sibling();
    let spots: Vec<V3> = (0..8).map(|k| [LEG_FROM[0] - 100.0 * (k % 4) as f32, 0.0, -150.0 + 250.0 * (k / 4) as f32]).collect();
    assert_eq!(t.raise_team(&mut sim, &spots, 0.0).len(), 8);
    t.set_plan(1, &leg(), false);
    for (k, m) in t.members.iter().enumerate() {
        sim.arm(m.slot, &[(super::super::far::tests::gun(), 3)]);
        sim.players[m.slot].player = Player { on_ground: true, ..Player::new(spots[k]) };
    }
    squad.add_team(t);
    sim.players[HUMAN].player = Player::new([-14500.0, 0.0, 300.0]);
    sim.npcs = (0..30).map(|i| silent_at(AHEAD[0] + 14000.0 + 120.0 * (i / 10) as f32, -450.0 + 100.0 * (i % 10) as f32)).collect();
    squad.set_ai(RainbowAi::Elite, 3);
    let (mut most, mut stopped) = (0, 0);
    for _ in 0..600 {
        for n in &mut sim.npcs {
            n.health.hp = f32::MAX;
        }
        RAYS.with(|r| r.set(0));
        squad.tick(&mut sim, HUMAN, Input::default());
        most = most.max(RAYS.with(|r| r.get()));
        stopped += squad.others[0].held_by_far_stop() as usize;
    }
    assert!(stopped > 60, "stopped {stopped} ticks");
    assert!(most <= 48, "{most} lines in one tick");
}
