//! The terrorists by difficulty (`Sim::elite_balance`, the setting `elite_balance`): each lever alone, on a flat floor with one
//! guard and the men he faces.

use super::tests::{lost_game, stand_at};
use super::*;
use crate::mission::Difficulty;
use crate::sim::brain::balance::{Balance, row};
use crate::sim::fightlog::{FightEvent, FightLog};
use crate::sim::{Event, Input, Sim, TICK};

/// How far the guard sees
const REACH: f32 = 4000.0;
/// Where the guard stands, clear of the demo map's rooms; he faces down the z axis
const POST: V3 = [0.0, 0.0, -20000.0];

/// A player's place `dist` in front of the guard
fn off(dist: f32) -> V3 {
    [POST[0], POST[1], POST[2] - dist]
}

/// Behind the guard, out of his view
const BEHIND: V3 = [300.0, 0.0, -19000.0];

/// One alert guard on a flat floor who goes by `balance`
fn guard(balance: Option<Balance>) -> Sim {
    let mut sim = lost_game("Investigate", &[POST], true);
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 40000.0, &[]);
    sim.npcs[0].mind.as_mut().unwrap().sight = REACH;
    sim.elite_balance = balance;
    sim.players[0].player.pos = BEHIND;
    sim
}

/// A row with one lever and none of the others
fn only(notice: f32, reaction: f32, spread: f32) -> Option<Balance> {
    Some(Balance { notice, reaction, spread, ..row(Difficulty::Hard) })
}

fn mind(sim: &Sim) -> &Mind {
    sim.npcs[0].mind.as_ref().unwrap()
}

/// The ticks until the guard has a target with the player standing at `to`, if he ever has one in `seconds`
fn ticks_to_target(sim: &mut Sim, to: V3, seconds: f32) -> Option<usize> {
    let (mut ticks, mut found) = (0, None);
    stand_at(sim, to, seconds, |s| {
        ticks += 1;
        if found.is_none() && s.npcs[0].mind.as_ref().unwrap().target.is_some() {
            found = Some(ticks);
        }
    });
    found
}

fn near(got: usize, seconds: f32) {
    let want = 1.0 + seconds / TICK;
    assert!((got as f32 - want).abs() < 1.5, "{got} ticks, {want} wanted");
}

#[test]
fn a_newly_seen_man_is_a_target_only_after_the_notice_time_for_the_distance() {
    for (balance, dist, seconds) in [(only(0.6, 0.0, 1.0), 2000.0, 0.3), (only(0.6, 0.0, 1.0), 3000.0, 0.45), (only(0.3, 0.0, 1.0), 2000.0, 0.15)] {
        near(ticks_to_target(&mut guard(balance), off(dist), 2.0).expect("noticed"), seconds);
    }
    assert_eq!(ticks_to_target(&mut guard(None), off(2000.0), 2.0), Some(1), "sight itself is instant");
}

#[test]
fn within_ten_metres_a_man_is_noticed_at_once() {
    assert_eq!(ticks_to_target(&mut guard(Some(row(Difficulty::Easy))), off(900.0), 1.0), Some(1));
}

#[test]
fn a_guard_who_already_fights_takes_a_new_man_at_once() {
    let mut sim = guard(Some(row(Difficulty::Easy)));
    sim.npcs[0].mind.as_mut().unwrap().target = Some(1);
    assert_eq!(ticks_to_target(&mut sim, off(2000.0), 1.0), Some(1));
}

#[test]
fn a_man_he_fought_is_not_noticed_anew_after_a_blink_behind_cover() {
    let mut sim = guard(Some(row(Difficulty::Easy)));
    assert!(ticks_to_target(&mut sim, off(2000.0), 2.0).is_some());
    stand_at(&mut sim, BEHIND, 1.0, |_| {});
    assert_eq!(mind(&sim).target, None);
    sim.npcs[0].yaw = 180.0;
    assert_eq!(ticks_to_target(&mut sim, off(2000.0), 1.0), Some(1));
}

#[test]
fn the_players_man_and_an_ai_man_are_noticed_after_the_same_time() {
    let played = ticks_to_target(&mut guard(Some(row(Difficulty::Easy))), off(2000.0), 2.0);
    let mut sim = guard(Some(row(Difficulty::Easy)));
    let man = sim.add_player(BEHIND).unwrap();
    sim.players[man].active = true;
    sim.players[0].active = false;
    let (mut ticks, mut found) = (0, None);
    for _ in 0..(2.0 / TICK) as usize {
        sim.players[man].player.pos = off(2000.0);
        sim.tick(&vec![Input::default(); man + 1], TICK);
        ticks += 1;
        if found.is_none() && mind(&sim).target == Some(man) {
            found = Some(ticks);
        }
    }
    assert_eq!(found, played);
    near(found.unwrap(), 0.3);
}

#[test]
fn the_sight_distance_is_the_same_on_every_difficulty_and_with_the_setting_off() {
    for balance in [None, Some(row(Difficulty::Easy)), Some(row(Difficulty::Medium)), Some(row(Difficulty::Hard))] {
        assert!(ticks_to_target(&mut guard(balance), off(REACH * 0.98), 3.0).is_some(), "{balance:?}");
        assert_eq!(ticks_to_target(&mut guard(balance), off(REACH * 1.02), 3.0), None, "{balance:?}");
    }
}

/// The guard's shots at the man standing `dist` off, in `seconds`: when each was fired and how far off his aim it went, radians
fn shots(sim: &mut Sim, dist: f32, seconds: f32) -> Vec<(f32, f32)> {
    sim.fight_log = Some(FightLog::new());
    let mut out = Vec::new();
    let mut read = 0;
    for _ in 0..(seconds / TICK) as usize {
        sim.players[0].player.pos = off(dist);
        sim.tick(&[Input::default()], TICK);
        let events = &sim.fight_log.as_ref().unwrap().events;
        for e in &events[read..] {
            if let FightEvent::Shot { shooter: crate::eventlog::Actor::Npc(0), dir, .. } = e {
                let aim = mind(sim).aim_dir.unwrap();
                let cross = [aim[1] * dir[2] - aim[2] * dir[1], aim[2] * dir[0] - aim[0] * dir[2], aim[0] * dir[1] - aim[1] * dir[0]];
                let dot = aim[0] * dir[0] + aim[1] * dir[1] + aim[2] * dir[2];
                out.push((sim.time, (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt().atan2(dot)));
            }
        }
        read = events.len();
    }
    out
}

#[test]
fn extra_reaction_alone_holds_the_first_shot_that_much_longer() {
    let first = |balance| shots(&mut guard(balance), 800.0, 4.0).first().expect("he fires").0;
    let (without, with) = (first(None), first(only(0.0, 0.3, 1.0)));
    assert!((with - without - 0.3).abs() <= 2.0 * TICK, "{without} then {with}");
}

#[test]
fn a_wider_first_spread_alone_throws_the_first_shots_wider_and_falls_back_over_a_second() {
    let (without, with) = (shots(&mut guard(None), 2000.0, 4.0), shots(&mut guard(only(0.0, 0.0, 1.5)), 2000.0, 4.0));
    assert!(without.len() > 3 && without.len() == with.len(), "{} and {}", without.len(), with.len());
    let start = without[0].0;
    for (a, b) in without.iter().zip(&with) {
        assert_eq!(a.0, b.0, "fired at the same times");
        let want = 1.0 + 0.5 * (1.0 - (a.0 - start)).clamp(0.0, 1.0);
        assert!((b.1 / a.1 - want).abs() < 0.02, "{}s after the first: {} wider, {want} wanted", a.0 - start, b.1 / a.1);
    }
    assert!(without.last().unwrap().0 - start > 1.0, "shots past the second");
}

/// What the guard is and has done, to compare two games tick for tick
fn state(sim: &Sim) -> String {
    let m = mind(sim);
    format!("{:?} {} {} {:?} {:?} {} {} {:?}", m.target, m.on_target_since, m.ammo, m.aim, m.aim_dir, m.next_shot, sim.rng, sim.players[0].respawn_at)
}

#[test]
fn the_hardest_row_plays_tick_for_tick_as_the_setting_off() {
    let run = |balance| {
        let mut sim = guard(balance);
        let mut seen = Vec::new();
        for dist in [2000.0, 900.0, 3000.0] {
            stand_at(&mut sim, off(dist), 3.0, |s| seen.push(state(s)));
            stand_at(&mut sim, BEHIND, 1.0, |s| seen.push(state(s)));
        }
        seen
    };
    let (without, with) = (run(None), run(Some(row(Difficulty::Hard))));
    assert_eq!(without.len(), with.len());
    for (tick, (a, b)) in without.iter().zip(&with).enumerate() {
        assert_eq!(a, b, "tick {tick}");
    }
}

#[test]
fn a_first_sight_is_logged_with_its_distance_the_sight_and_the_notice_time() {
    let mut sim = guard(Some(row(Difficulty::Easy)));
    let mut lines = Vec::new();
    for _ in 0..(1.0 / TICK) as usize {
        sim.players[0].player.pos = off(2000.0);
        lines.extend(sim.tick(&[Input::default()], TICK).into_iter().filter_map(|e| match e {
            Event::Log(l) if l.contains("sights player 0") => Some(l),
            _ => None,
        }));
    }
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("2001 units off") && lines[0].contains("sight 4000") && lines[0].contains("0.30s"), "{}", lines[0]);
}

/// The guard's first shot at the man standing `dist` off: when, and what his spread closed from after it (his spread at the
/// shot, opened by it)
fn first_round(sim: &mut Sim, dist: f32) -> (f32, f32) {
    sim.fight_log = Some(FightLog::new());
    for k in 1..(5.0 / TICK) as usize {
        sim.players[0].player.pos = off(dist);
        sim.tick(&[Input::default()], TICK);
        if sim.fight_log.as_ref().unwrap().events.iter().any(|e| matches!(e, FightEvent::Shot { shooter: crate::eventlog::Actor::Npc(0), .. })) {
            return (k as f32 * TICK, mind(sim).aim.from);
        }
    }
    panic!("no shot");
}

#[test]
fn the_extra_reaction_holds_the_trigger_without_narrowing_the_first_round() {
    // A gun whose spread is still closing when the pause is over
    let slow = |balance| {
        let mut sim = guard(balance);
        sim.npcs[0].mind.as_mut().unwrap().gun.close = 3.0;
        sim
    };
    for dist in [800.0, 2000.0] {
        let (t0, spread0) = first_round(&mut slow(None), dist);
        let (t1, spread1) = first_round(&mut slow(only(0.0, 0.3, 1.0)), dist);
        assert!(spread1 >= spread0 - 1e-6, "{dist}: {spread1} narrower than {spread0}");
        assert!(t1 - t0 >= 0.3 - TICK, "{t0} and {t1}");
    }
}

#[test]
fn the_extra_reaction_holds_a_servers_terrorist_too() {
    // A server's terrorists keep the older fire gate (`Sim::original_brain` off)
    let server = |balance| {
        let mut sim = guard(balance);
        sim.original_brain = false;
        first_round(&mut sim, 800.0).0
    };
    let (t0, t1) = (server(None), server(only(0.0, 0.3, 1.0)));
    assert!(t1 - t0 >= 0.3 - TICK, "{t0} and {t1}");
}

/// The guard fires at the first man for 3 s, then a second man in his view hits him: when he first fires at that man after
/// it, the spread after that round, and the line that says what the first round was
fn after_a_new_shooter(balance: Option<Balance>) -> (f32, f32, Option<String>) {
    let mut sim = guard(balance);
    stand_at(&mut sim, off(800.0), 3.0, |_| {});
    let other = [200.0, 0.0, POST[2] - 800.0];
    let man = sim.add_player(other).unwrap();
    let now = sim.time;
    sim.npcs[0].mind.as_mut().unwrap().shot_by(man, other, now, true);
    let mut line = None;
    for k in 1..(5.0 / TICK) as usize {
        (sim.players[0].player.pos, sim.players[man].player.pos) = (off(800.0), other);
        for e in sim.tick(&vec![Input::default(); man + 1], TICK) {
            let Event::Log(l) = e else { continue };
            if l.contains(&format!("first round at player {man}")) {
                line = Some(l.clone());
            }
            if l.contains(&format!("fires at player {man}")) {
                return (k as f32 * TICK, mind(&sim).aim.from, line);
            }
        }
    }
    panic!("never fired at the new man");
}

#[test]
fn a_man_who_shoots_him_is_a_new_target_for_the_reaction_and_the_first_spread() {
    let (t0, spread0, _) = after_a_new_shooter(None);
    let (t1, spread1, line) = after_a_new_shooter(only(0.0, 0.3, 1.5));
    assert!(t1 >= 0.3 && t1 > t0 + 0.3 - TICK, "{t0} and {t1}");
    assert!(spread1 >= spread0 - 1e-6, "{spread1} narrower than {spread0}");
    assert!(line.as_deref().is_some_and(|l| l.contains("x1.50")), "{line:?}");
    // The hardest row changes nothing here either
    let (hard, spread, _) = after_a_new_shooter(Some(row(Difficulty::Hard)));
    assert_eq!((hard, spread), (t0, spread0));
}

/// When the guard first fires on the hostage, from the start
fn hostage_shot(mut sim: Sim, balance: Option<Balance>) -> f32 {
    (sim.god, sim.elite_balance) = (true, balance);
    let input = Input { observer: Some([0.0, 0.0, -350.0]), ..Default::default() };
    for k in 1..(12.0 / TICK) as usize {
        if sim.tick(&[input], TICK).iter().any(|e| matches!(e, Event::Log(l) if l.contains("fires at character 1"))) {
            return k as f32 * TICK;
        }
    }
    panic!("never fired on the hostage");
}

#[test]
fn an_armed_hostage_and_a_named_target_take_the_notice_time_too() {
    use super::tests::{enemy_hunt, prisoner};
    // A notice time long enough to show beside the walk and the pause
    let slow = Some(Balance { notice: 8.0, near: 0.0, ..only(0.0, 0.0, 1.0).unwrap() });
    let seen_as_a_prisoner = || prisoner(vec![Step::EngageHostages(true), Step::Guard(10000.0)], true);
    let named = || enemy_hunt(vec![Step::EngageHostages(true), Step::Target("Hostage1".into())], true).map(|mut sim| {
        sim.npcs[0].yaw = 165.0;
        sim
    });
    for scene in [&seen_as_a_prisoner as &dyn Fn() -> Option<Sim>, &named] {
        let Some(sim) = scene() else { return };
        let (off, on) = (hostage_shot(sim, None), hostage_shot(scene().unwrap(), slow));
        assert!(on - off >= 1.0, "{off} and {on}");
    }
}

/// A guard and a wall halfway to a man `dist` off that leaves only the top of his head over it, the elite team's parts on
fn over_a_wall(balance: Option<Balance>, dist: f32) -> Sim {
    let mut sim = guard(balance);
    let params = sim.world.params();
    let top = (params.eye_height + 0.97 * params.body_height(false)) / 2.0;
    let at = POST[2] - dist / 2.0;
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 40000.0, &[([-600.0, 0.0, at - 5.0], [600.0, top, at + 5.0])]);
    (sim.shown_parts, sim.aim_at_seen_part) = (true, true);
    sim
}

#[test]
fn the_head_over_a_wall_and_the_notice_time_run_together_and_the_longer_counts() {
    let dist = 2000.0;
    let alone = ticks_to_target(&mut over_a_wall(None, dist), off(dist), 4.0).expect("the top of his head is noticed");
    assert!(alone > 2, "{alone}");
    for notice in [0.6, 6.0] {
        let need = 1 + (notice * dist / REACH / TICK).round() as usize;
        let got = ticks_to_target(&mut over_a_wall(only(notice, 0.0, 1.0), dist), off(dist), 6.0).expect("noticed");
        assert!(got.abs_diff(alone.max(need)) <= 1, "{got}: {alone} for the head, {need} to notice");
    }
}

#[test]
fn only_the_time_he_sees_a_man_counts_and_a_longer_gap_starts_anew() {
    for (hidden, rest) in [(0.2, 0.2), (0.3, 0.3)] {
        let mut sim = guard(only(0.6, 0.0, 1.0));
        stand_at(&mut sim, off(2000.0), 0.1, |_| {});
        stand_at(&mut sim, BEHIND, hidden, |_| {});
        assert_eq!(mind(&sim).target, None);
        near(ticks_to_target(&mut sim, off(2000.0), 1.0).expect("noticed"), rest);
    }
}

#[test]
fn a_man_who_takes_a_left_players_slot_is_noticed_anew() {
    // Noticed and fought before he left, and still being noticed as he left
    for before in [1.0, 0.2] {
        let mut sim = guard(only(0.6, 0.0, 1.0));
        stand_at(&mut sim, off(2000.0), before, |_| {});
        sim.remove_player(0);
        assert_eq!(sim.add_player(off(2000.0)), Some(0));
        near(ticks_to_target(&mut sim, off(2000.0), 1.0).expect("noticed"), 0.3);
    }
}

#[test]
fn with_the_setting_off_nothing_new_is_said() {
    let mut sim = guard(None);
    sim.shown_parts = true;
    for _ in 0..(1.0 / TICK) as usize {
        sim.players[0].player.pos = off(2000.0);
        let said = sim.tick(&[Input::default()], TICK);
        assert!(!said.iter().any(|e| matches!(e, Event::Log(l) if l.contains("sights player") || l.contains("first round"))));
    }
}
