//! A hostage's fright at shots (`Sim::hostage_fright`): the near miss, its fear and the one fear check of its life, the
//! scream, the startle and the panic, its run to cover, and being taken along again. The same whoever fired or takes it,
//! the man played, the AI's men or one watched, and nothing of it without the rule.

use std::rc::Rc;

use super::*;
use crate::collision::{CollisionWorld, Params};
use crate::mission::{Kind, Stance, Zone};
use crate::objectives::VicCond;
use crate::sht::tests::flat_level;
use crate::sim::hearing::Kind as Noise;
use crate::sim::hostage;
use crate::sim::rules::{Care, EscortTeam, MissionRules, Role};

/// A cover point at `at` against what lies the `side` way along x
fn cover_at(at: V3, side: f32) -> crate::sht::CoverPoint {
    crate::sht::CoverPoint { at, d1: [side, side], d2: [side, -side], crouch: false }
}

const HOSTAGE: V3 = [0.0, 0.0, -100.0];
const MAN: V3 = [0.0, 0.0, -350.0];

/// A hostage facing the player 250 away in the box room, standing, with the original's hearing and the rule as `rule`
/// says. Its Self-control is 50.
fn room(rule: bool) -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let npc = |name: &str, at: V3, terrorist| characters::Npc { pos: at, floor: at[1], yaw: 180.0, stance: Some(Stance::Stand), name: name.into(), terrorist, escortable: true, ..Default::default() };
    let mut sim = Sim::new(level, world, config, None, vec![npc("Tango", [400.0, 0.0, 400.0], true), npc("Hostage1", HOSTAGE, false)]);
    sim.add_player(MAN);
    (sim.god, sim.respawn) = (true, false);
    (sim.original_hearing, sim.area_floors, sim.hostage_follow, sim.escort_sight, sim.escort_known, sim.hostage_fright) = (true, true, true, true, true, rule);
    let zone = Zone::new([900.0, 0.0, 900.0], [950.0, 0.0, 950.0]);
    sim.start_rules(MissionRules::new(Kind::HostageRescue, VicCond::default(), vec![Role::Terrorist, Role::Hostage], Some(zone)));
    sim
}

fn fright(sim: &mut Sim) -> &mut hostage::Fright {
    &mut sim.rules.as_mut().unwrap().hostages[0].fright
}

fn care(sim: &Sim) -> Care {
    sim.rules.as_ref().unwrap().hostages[0].care
}

fn escort(sim: &mut Sim, on: bool) {
    sim.escort_teams = vec![EscortTeam { number: 1, escort: on, members: vec![0] }];
}

/// Ticks `seconds`: the log lines, and how many lines (speech) the hostage was heard to say
fn run(sim: &mut Sim, seconds: f32) -> (Vec<String>, usize) {
    let (mut log, mut lines) = (Vec::new(), 0);
    for _ in 0..(seconds / TICK).round().max(1.0) as usize {
        let from = sim.heard.len();
        for e in sim.tick(&[Input::default()], TICK) {
            if let Event::Log(l) = e {
                log.push(l);
            }
        }
        lines += sim.heard.iter().skip(from.min(sim.heard.len())).filter(|h| h.by == Some(1) && h.kinds == Noise::Speech.bit()).count();
    }
    (log, lines)
}

/// A bullet of the player's passing 60 from the hostage, one a tick until it panics, at most `most` of them
fn shoot_past(sim: &mut Sim, most: usize) -> (Vec<String>, usize) {
    let (mut log, mut lines) = (Vec::new(), 0);
    for _ in 0..most {
        let at = sim.npcs[1].pos;
        sim.note_near_misses([at[0] + 60.0, 100.0, at[2] - 500.0], [0.0, 0.0, 1.0], Shooter::Player(0), None, None, None);
        let (l, n) = run(sim, TICK);
        log.extend(l);
        lines += n;
        if fright(sim).panic.is_some() {
            break;
        }
    }
    (log, lines)
}

fn has(log: &[String], words: &str) -> bool {
    log.iter().any(|l| l.contains(words))
}

#[test]
fn a_bullet_past_a_hostage_panics_it_by_the_rule_alone() {
    for rule in [false, true] {
        let mut sim = room(rule);
        let (log, lines) = shoot_past(&mut sim, 40);
        assert_eq!((fright(&mut sim).panic.is_some(), has(&log, "hostage Hostage1 panics"), lines > 0), (rule, rule, rule), "rule {rule}: {log:?}");
    }
}

#[test]
fn a_hostages_bullet_is_no_near_miss_to_a_hostage_and_a_terrorists_is() {
    for (by, want) in [(Shooter::Character(1), false), (Shooter::Character(0), true)] {
        let mut sim = room(true);
        // Character 0 is a terrorist by its mind
        sim.npcs[0].mind = Some(terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 10.0, crate::sim::aim::MP5K, 30, 3));
        for _ in 0..40 {
            sim.note_near_misses([60.0, 100.0, -600.0], [0.0, 0.0, 1.0], by, None, None, None);
            run(&mut sim, TICK);
        }
        assert_eq!(fright(&mut sim).panic.is_some(), want, "{by:?}");
    }
}

#[test]
fn a_hit_frightens_by_its_wounds_and_fear_wears_off() {
    let mut u = || 1.0;
    let mut fear = 0.0;
    // Two wounds, the top draw: 20 each, less 1.5 a second
    hostage::frighten(&mut fear, Some(2), 0, &mut false, false, 1.0, &mut u);
    assert_eq!(fear, 40.0 - 1.5);
    // A stun with no wound adds nothing; a captive's fear wears off by up to 5 a second
    hostage::frighten(&mut fear, Some(0), 0, &mut false, true, 1.0, &mut u);
    assert_eq!(fear, 38.5 - 5.0);
    let mut low = || 0.0;
    hostage::frighten(&mut fear, Some(2), 0, &mut false, false, 0.0, &mut low);
    assert_eq!(fear, 33.5 + 10.0);
    hostage::frighten(&mut fear, None, 0, &mut false, false, 100.0, &mut low);
    assert_eq!(fear, 0.0, "never below nothing");
}

#[test]
fn the_first_man_it_sees_go_down_frightens_more_than_the_later_ones() {
    let mut top = || 1.0;
    for (captive, first, later) in [(false, 70.0, 30.0), (true, 40.0, 20.0)] {
        let (mut fear, mut seen) = (0.0, false);
        hostage::frighten(&mut fear, None, 1, &mut seen, captive, 0.0, &mut top);
        assert_eq!((fear, seen), (first, true), "captive {captive}");
        hostage::frighten(&mut fear, None, 2, &mut seen, captive, 0.0, &mut top);
        assert_eq!(fear, first + 2.0 * later, "captive {captive}");
    }
}

#[test]
fn a_man_it_sees_go_down_frightens_it_once() {
    let mut sim = room(true);
    sim.npcs[0].pos = [100.0, 0.0, -300.0];
    run(&mut sim, TICK);
    sim.npcs[0].health.hp = 0.0;
    sim.npcs[0].health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: sim.time };
    run(&mut sim, 2.0 * TICK);
    let first = fright(&mut sim).fear;
    assert!(first > 4.9, "{first}");
    run(&mut sim, 1.0);
    assert!(fright(&mut sim).fear < first, "once: it only wears off");
}

#[test]
fn difficulty_changes_a_hostages_courage() {
    use crate::mission::Difficulty::{Easy, Hard, Medium};
    assert_eq!([Easy, Medium, Hard].map(|d| hostage::skill(50, d)), [60, 50, 40]);
    assert_eq!([hostage::skill(100, Easy), hostage::skill(0, Hard), hostage::skill(120, Medium)], [100, 0, 100]);
}

/// Sets its fear so that its fear level is `level` (its Self-control is 50)
fn scare(sim: &mut Sim, level: f32) {
    fright(sim).fear = 50.0 + level + 0.9;
}

#[test]
fn the_one_fear_check_screams_and_startles_below_25_and_panics_from_it() {
    for (level, panics) in [(10.0, false), (30.0, true)] {
        let mut sim = room(true);
        scare(&mut sim, level);
        let (log, lines) = run(&mut sim, 0.2);
        assert_eq!(fright(&mut sim).panic.is_some(), panics, "level {level}: {log:?}");
        // Below 25 a scream and, with the startle's motion, its line; at 25 and over one panic line
        assert_eq!((has(&log, "screams"), has(&log, "startles"), lines), if panics { (false, false, 1) } else { (true, true, 2) }, "level {level}: {log:?}");
        // Once in its life
        scare(&mut sim, 40.0);
        fright(&mut sim).panic = None;
        run(&mut sim, 0.2);
        assert!(fright(&mut sim).panic.is_none(), "level {level}: a second check");
    }
}

#[test]
fn a_sitting_hostage_never_startles_or_runs() {
    for stance in [Stance::SitInChair, Stance::Slouch] {
        let mut sim = room(true);
        sim.npcs[1].stance = Some(stance);
        scare(&mut sim, 10.0);
        let (log, lines) = run(&mut sim, 0.2);
        assert_eq!((has(&log, "screams"), has(&log, "startles"), lines), (true, false, 1), "{stance:?}: {log:?}");
        let (log, _) = shoot_past(&mut sim, 40);
        assert!(fright(&mut sim).panic.is_none() && !sim.npcs[1].walking && sim.npcs[1].stance == Some(stance), "{stance:?}: {log:?}");
    }
}

#[test]
fn a_scream_or_panic_line_waits_for_its_voice_guard() {
    let mut sim = room(true);
    shoot_past(&mut sim, 40);
    // Already panicking: more near misses bring a line only, and none until the guard is free (the line's length, nothing
    // for a line the game lacks, and two seconds)
    let mut waited = 0.0;
    loop {
        let at = sim.npcs[1].pos;
        sim.note_near_misses([at[0] + 60.0, 100.0, at[2] - 500.0], [0.0, 0.0, 1.0], Shooter::Player(0), None, None, None);
        let free = fright(&mut sim).guard.free();
        let lines = run(&mut sim, TICK).1;
        waited += TICK;
        if lines > 0 {
            assert_eq!(lines, 1);
            break;
        }
        assert!(!free && waited < 8.0, "no line {waited} s on");
    }
    assert!(waited > 1.9, "{waited}");
}

#[test]
fn the_startle_motions_go_by_the_posture_it_is_in() {
    let at = |stance| [0.0, 0.34, 0.67, 0.84, 0.99].map(|u| hostage::startle_motion(stance, u));
    assert_eq!(at(Some(Stance::Kneel)), ["hrk_3", "hrk_4", "hrk_5", "hrk_5", "hrk_5"]);
    assert_eq!([0.0, 0.2, 0.4, 0.55, 0.7, 0.9].map(|u| hostage::startle_motion(Some(Stance::Stand), u)), ["hrc_3", "hrc_4", "hrc_5", "hru_2", "hru_1", "hru_4"]);
    assert_eq!(hostage::startle_motion(None, 0.0), "hrc_3");
    for stance in [Stance::Squat, Stance::Cower, Stance::Sit, Stance::Lean] {
        assert_eq!(at(Some(stance)), ["rr_6"; 5], "{stance:?}");
    }
}

#[test]
fn every_startle_motion_is_in_the_game() {
    if !std::path::Path::new("data/motion").exists() {
        return;
    }
    for m in ["hrk_3", "hrk_4", "hrk_5", "hrc_3", "hrc_4", "hrc_5", "hru_2", "hru_1", "hru_4", "rr_6"] {
        assert!(hostage::MOTIONS.contains(&m), "{m} is not loaded");
        assert!(crate::util::find_file(std::path::Path::new("data/motion"), m, "dam").is_some(), "no motion {m}");
    }
}

#[test]
fn the_lines_are_picked_as_the_notes_have_them() {
    use crate::sim::original_ai::HOSTAGE_CUES;
    let word = |cue: usize| HOSTAGE_CUES[cue];
    assert_eq!([false, true].map(|c| word(hostage::scream_cue(c))), ["hx_scrm1", "hx_scrm2"]);
    assert_eq!([false, true].map(|c| word(hostage::startle_cue(c))), ["hx_strt1", "hx_strt2"]);
    assert_eq!([0.0, 0.5, 0.9].map(|u| word(hostage::panic_cue(u))), ["hx_pan1", "hx_pan2", "hx_pan3"]);
}

#[test]
fn a_panicking_hostage_runs_to_cover_again_and_again() {
    let mut sim = room(true);
    // Two cover points, each to be found from the other
    let cover = [cover_at([300.0, 0.0, -100.0], -1.0), cover_at([-300.0, 0.0, -100.0], 1.0)];
    sim.sht = Some(flat_level(500.0, cover.to_vec(), Vec::new()));
    shoot_past(&mut sim, 40);
    let mut visited = Vec::new();
    for _ in 0..(40.0 / TICK) as usize {
        run(&mut sim, TICK);
        for (k, x) in [300.0, -300.0].into_iter().enumerate() {
            if (sim.npcs[1].pos[0] - x).abs() < 60.0 && visited.last() != Some(&k) {
                visited.push(k);
            }
        }
    }
    assert!(visited.len() >= 3, "it ran to and fro: {visited:?}, at {:?}", sim.npcs[1].pos);
    assert!(fright(&mut sim).panic.is_some(), "its fear gone, it panics on");
}

#[test]
fn a_near_miss_four_seconds_into_a_panic_starts_it_over() {
    let mut sim = room(true);
    shoot_past(&mut sim, 40);
    let began = fright(&mut sim).panic.unwrap().since;
    for (wait, over) in [(1.0, false), (4.0, true)] {
        run(&mut sim, wait);
        let at = sim.npcs[1].pos;
        sim.note_near_misses([at[0] + 60.0, 100.0, at[2] - 500.0], [0.0, 0.0, 1.0], Shooter::Player(0), None, None, None);
        run(&mut sim, TICK);
        assert_eq!(fright(&mut sim).panic.unwrap().since > began, over, "after {wait} s more");
    }
}

#[test]
fn a_panic_leaves_the_escort_and_the_escort_in_sight_takes_it_again() {
    let mut sim = room(true);
    escort(&mut sim, true);
    run(&mut sim, 0.5);
    assert_eq!(care(&sim), Care::Following(0));
    // The team off the hostage's sight: it panics and stays its own
    sim.players[0].active = false;
    let (log, _) = shoot_past(&mut sim, 40);
    assert_eq!(care(&sim), Care::Waiting, "{log:?}");
    assert!(fright(&mut sim).panic.is_some());
    sim.players[0].active = true;
    sim.npcs[1].yaw = (MAN[0] - sim.npcs[1].pos[0]).atan2(MAN[2] - sim.npcs[1].pos[2]).to_degrees();
    run(&mut sim, 0.2);
    assert_eq!(care(&sim), Care::Following(0));
    assert!(fright(&mut sim).panic.is_none(), "the join empties its plan");
    // A new near miss can start a panic again, and the fear check stays spent
    let (log, _) = shoot_past(&mut sim, 40);
    assert!(has(&log, "panics"), "{log:?}");
}

#[test]
fn terrorists_may_fire_on_it_two_seconds_into_a_panic_and_ever_after() {
    let mut sim = room(true);
    shoot_past(&mut sim, 40);
    run(&mut sim, 1.8);
    assert!(!sim.npcs[1].fair_game);
    run(&mut sim, 0.4);
    assert!(sim.npcs[1].fair_game);
    fright(&mut sim).panic = None;
    run(&mut sim, TICK);
    assert!(sim.npcs[1].fair_game);
}

#[test]
fn a_following_hostage_and_one_taken_are_captives_as_its_file_has_it() {
    // Threat file, plan mode, who has it, long panicked
    let c = hostage::captive;
    let (free, led, held) = (Care::Waiting, Care::Following(0), Care::Taken(0));
    assert_eq!([free, led, held].map(|h| c(false, true, h, false)), [false, true, false], "no threat: with an operative's team");
    assert_eq!([free, led, held].map(|h| c(true, false, h, false)), [false, false, true], "a threat: with a terrorist's team");
    assert_eq!([free, led, held].map(|h| c(true, true, h, false)), [true, false, true], "a threat whose plan holds it captive");
    assert_eq!([free, led, held].map(|h| c(true, true, h, true)), [false; 3], "a threat that has panicked");
}

#[test]
fn a_hostage_at_cover_in_a_doorway_does_not_hold_up_the_team_behind_it() {
    // The box room drawn in to a corridor 90 wide, and a hostage crouched in the middle of it
    let mut map = crate::demo::map();
    let narrow = 45.0 / map.geometries.objects[0].vertices.iter().map(|v| v.x.abs()).fold(0.0, f32::max);
    for v in &mut map.geometries.objects[0].vertices {
        v.x *= narrow;
    }
    let level = Rc::new(map);
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let npc = characters::Npc { pos: [0.0, 0.0, 0.0], floor: 0.0, stance: Some(Stance::Kneel), name: "Hostage1".into(), escortable: true, ..Default::default() };
    let mut sim = Sim::new(level, world, config, None, vec![npc]);
    sim.add_player([0.0, 0.0, -300.0]);
    (sim.god, sim.respawn, sim.area_floors, sim.human_collision, sim.hostage_fright) = (true, false, true, true, true);
    sim.start_rules(MissionRules::new(Kind::HostageRescue, VicCond::default(), vec![Role::Hostage], None));
    sim.rules.as_mut().unwrap().hostages[0].fright.panic = Some(hostage::Panic { since: 0.0, run: None });
    let input = Input { forward: true, run: true, ..Default::default() };
    for _ in 0..(8.0 / TICK) as usize {
        sim.tick(&[input], TICK);
    }
    assert!(sim.players[0].player.pos[2] > 100.0, "held at {:?}, hostage at {:?}", sim.players[0].player.pos, sim.npcs[0].pos);
}
