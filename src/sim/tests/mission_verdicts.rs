//! Who counts as having seen the team and as having killed whom, for a mission's conditions (`Sim::mission_verdicts`).

use std::rc::Rc;

use super::*;
use crate::collision::Params;
use crate::combat::BodyPart;
use crate::mission::Stance;
use crate::mission::Kind;
use crate::objectives::{Outcome, VicCond};
use crate::sim::characters::Npc;
use crate::sim::rules::{MissionRules, Role};

const SEEN: &str = "HUMAN_CLASS_CONDITION TEAM_MEMBERS\nDESCRIPTION S\nHAS_BEEN_SEEN 1\nNUMBER ANY\nRESULT FAILURE\n";
const BY_TEAM: &str = "TERRORIST_CASUALTY_COUNT\nDESCRIPTION T\nTHRESHOLD ANY\nKILLED_BY_TEAM 1\nRESULT FAILURE\n";
const KILL_ALL: &str = crate::objectives::KILL_ALL;
const TANGO: usize = 0;
const HOSTAGE: usize = 2;

fn npc(name: &str, at: V3) -> Npc {
    Npc { pos: at, floor: at[1], stance: Some(Stance::Stand), name: name.into(), ..Npc::default() }
}

/// The demo room: two terrorists, a hostage, and the operative near the south wall
fn room(text: &str, verdicts: bool) -> Sim {
    room_of(text, verdicts, None)
}

fn room_of(text: &str, verdicts: bool, chars: Option<characters::Characters>) -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let npcs = vec![npc("Tango", [0.0, 0.0, 300.0]), npc("Tango2", [-300.0, 0.0, 300.0]), npc("Hostage1", [300.0, 0.0, -100.0])];
    let mut sim = Sim::new(level, world, config, chars, npcs);
    sim.add_player([0.0, 0.0, -350.0]);
    (sim.god, sim.respawn, sim.mission_verdicts) = (true, false, verdicts);
    sim.gunfire = None;
    sim.start_rules(MissionRules::new(Kind::Recon, VicCond::parse(text), vec![Role::Terrorist, Role::Terrorist, Role::Hostage], None));
    sim
}

fn run(sim: &mut Sim) {
    for _ in 0..6 {
        sim.tick(&[Input::default(), Input::default()][..sim.players.len()], TICK);
    }
}

fn lost(sim: &Sim) -> bool {
    matches!(sim.mission_status().unwrap().outcome, Outcome::Failed(Some(_)))
}

/// Character `i` faces the point `at`
fn face(sim: &mut Sim, i: usize, at: V3) {
    sim.npcs[i].yaw = (at[0] - sim.npcs[i].pos[0]).atan2(at[2] - sim.npcs[i].pos[2]).to_degrees();
}

#[test]
fn a_hostage_who_sees_an_operative_in_full_has_seen_the_team() {
    for ai in [false, true] {
        let mut sim = room(SEEN, true);
        sim.players[0].ai_played = ai;
        let at = sim.players[0].player.pos;
        face(&mut sim, HOSTAGE, at);
        run(&mut sim);
        assert!(lost(&sim), "ai {ai}");
    }
    let mut sim = room(SEEN, false);
    let at = sim.players[0].player.pos;
    face(&mut sim, HOSTAGE, at);
    run(&mut sim);
    assert!(!lost(&sim), "older games ask the terrorists only");
}

#[test]
fn a_glimpse_a_dead_hostage_and_one_not_in_play_see_nobody() {
    // Past the sight: a glimpse at most
    let mut sim = room(SEEN, true);
    sim.sight = 300.0;
    let (_, range) = super::terrorist::view_of(crate::mission::Alertness::Bored, sim.sight);
    let at = sim.players[0].player.pos;
    sim.npcs[HOSTAGE].pos = [at[0], at[1], at[2] + range * 1.1];
    face(&mut sim, HOSTAGE, at);
    run(&mut sim);
    assert!(!lost(&sim), "a glimpse");
    for dead in [true, false] {
        let mut sim = room(SEEN, true);
        let at = sim.players[0].player.pos;
        face(&mut sim, HOSTAGE, at);
        if dead {
            sim.npcs[HOSTAGE].health.hp = 0.0;
            sim.npcs[HOSTAGE].health.state = combat::NpcState::Dead { motion: "thdu_1", start: 0.0 };
        } else {
            sim.npcs[HOSTAGE].inactive = true;
        }
        run(&mut sim);
        assert!(!lost(&sim), "dead {dead}");
    }
}

/// A frag beside the first terrorist, thrown `by`, that kills him
fn frag_on_tango(sim: &mut Sim, by: Occupant) {
    let chart = |of: &str, what: &str, damage: &str| format!("BeginChart\n0.0 100000.0 {damage}\nBeginList\n\"{what}\" 1 100\nEndList\nEndChart\n//{of}\n");
    let device = "\"Grenade\" 0 \"grenade\"\n2.0 0.0\n15.0 15.0\n900.0 900.0\n0.0 0.0\n1.0\n0.0 0.0\nBeginList\nEndList\n5.0 13.0\n0.0 0.0 0.0 0.0\n";
    let text = format!("BeginList\n{device}EndList\n{}{}", chart("stun", "no effect", ""), chart("kill", "dead", "10"));
    sim.ecm = crate::ecm::parse(&text).unwrap();
    sim.blast_rules = true;
    sim.explosion_damage([0.0, 100.0, 350.0], None, by, None, "Grenade", None, &mut Vec::new());
    assert!(sim.npcs[TANGO].health.is_dead() && !sim.npcs[1].health.is_dead(), "the frag kills the near one alone");
}

const NOBODYS: Occupant = Occupant { slot: usize::MAX, joined: 0 };

#[test]
fn a_terrorist_killed_by_a_terrorists_grenade_is_not_the_teams() {
    for (verdicts, by_team_counts) in [(true, false), (false, true)] {
        let mut sim = room(BY_TEAM, verdicts);
        frag_on_tango(&mut sim, NOBODYS);
        run(&mut sim);
        assert_eq!(lost(&sim), by_team_counts, "verdicts {verdicts}");
    }
    // The same frag thrown by an operative is the team's
    let mut sim = room(BY_TEAM, true);
    let by = Occupant { slot: 0, joined: sim.players[0].joined };
    frag_on_tango(&mut sim, by);
    run(&mut sim);
    assert!(lost(&sim));
    // He is down all the same
    let mut sim = room(KILL_ALL, true);
    frag_on_tango(&mut sim, NOBODYS);
    run(&mut sim);
    assert_eq!(sim.mission_status().unwrap().terrorists_left, 1);
}

#[test]
fn a_terrorist_who_falls_to_his_death_is_not_the_teams() {
    for (verdicts, by_team_counts) in [(true, false), (false, true)] {
        let mut sim = room(BY_TEAM, verdicts);
        sim.fall_wound(Actor::Npc(TANGO), crate::gfcm::Effect::Dead, BodyPart::Torso, &mut Vec::new());
        assert!(sim.npcs[TANGO].health.is_dead());
        run(&mut sim);
        assert_eq!(lost(&sim), by_team_counts, "verdicts {verdicts}");
    }
}

#[test]
fn a_terrorist_who_takes_his_own_life_is_not_the_teams() {
    let mut sim = room(BY_TEAM, true);
    sim.npcs[TANGO].mind = Some(crate::sim::terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 0.0, crate::sim::aim::MP5K, 30, 3));
    let team = sim.npcs[TANGO].mind.as_ref().unwrap().team;
    sim.kill_team(team, 0, &mut Vec::new());
    assert!(sim.npcs[TANGO].health.is_dead());
    run(&mut sim);
    assert!(!lost(&sim));
}

#[test]
fn a_terrorist_shot_by_the_player_or_an_ai_teammate_is_the_teams() {
    for ai in [false, true] {
        // A bullet needs a body to strike
        let Some(chars) = characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else {
            eprintln!("SKIPPED: no character data, so nobody is shot");
            return;
        };
        let mut sim = room_of(BY_TEAM, true, Some(chars));
        sim.players[0].ai_played = ai;
        // Ahead of the way he looks
        sim.npcs[TANGO].pos = [0.0, 0.0, -100.0];
        for _ in 0..400 {
            if sim.npcs[TANGO].health.is_dead() {
                break;
            }
            let fire = sim.tick_number() % 20 == 0;
            sim.tick(&[Input { fire, ..Input::default() }], TICK);
        }
        assert!(sim.npcs[TANGO].health.is_dead(), "ai {ai}: he was not shot: {:?} hp {} ammo {} at {:?} yaw {:?}", sim.npcs[TANGO].health.state, sim.npcs[TANGO].health.hp, sim.players[0].ammo, sim.players[0].player.pos, sim.players[0].look);
        run(&mut sim);
        assert!(lost(&sim), "ai {ai}");
    }
}

#[test]
fn a_hostage_killed_by_nobody_is_the_enemys_kill() {
    let enemy = "HOSTAGE_CASUALTY_COUNT\nDESCRIPTION E\nKILLED_BY_ENEMY 1\nTHRESHOLD ANY\nRESULT FAILURE\n";
    for (verdicts, counted) in [(true, true), (false, false)] {
        let mut sim = room(enemy, verdicts);
        sim.fall_wound(Actor::Npc(HOSTAGE), crate::gfcm::Effect::Dead, BodyPart::Torso, &mut Vec::new());
        assert!(sim.npcs[HOSTAGE].health.is_dead());
        run(&mut sim);
        assert_eq!(lost(&sim), counted, "verdicts {verdicts}");
    }
}

#[test]
fn a_surrendered_terrorist_and_a_fallen_one_are_told_apart() {
    for (give_up, counted) in [(true, true), (false, false)] {
        let mut sim = room(BY_TEAM, true);
        if give_up {
            let mut gave_up = crate::sim::terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 0.0, crate::sim::aim::MP5K, 30, 3);
            gave_up.spent = Some(crate::sim::terrorist::Spent::Surrendered);
            sim.npcs[TANGO].mind = Some(gave_up);
        } else {
            sim.fall_wound(Actor::Npc(TANGO), crate::gfcm::Effect::Dead, BodyPart::Torso, &mut Vec::new());
        }
        run(&mut sim);
        assert_eq!(lost(&sim), counted, "gave up {give_up}");
    }
}

#[test]
fn a_seen_condition_nothing_waits_for_asks_nobodys_sight() {
    for (text, asked) in [(SEEN.to_string(), true), (format!("OBJECT_CONDITION\nDESCRIPTION O\nOBJECT \"A\"\n{SEEN}DISABLES 0 1\n"), false)] {
        let mut sim = room(&text, true);
        sim.objective_event("A");
        sim.npcs[HOSTAGE].pos = [0.0, 0.0, -100.0];
        let man = sim.players[0].player.pos;
        face(&mut sim, HOSTAGE, man);
        run(&mut sim);
        assert_eq!(sim.rules.as_ref().unwrap().facts.team_seen, asked, "{text}");
    }
}

#[test]
fn the_last_man_down_on_the_tick_of_the_last_goal_loses() {
    let capsule = "OBJECT_CONDITION\nDESCRIPTION C\nOBJECT \"Capsule\"\nRESULT PARTIAL_SUCCESS\n";
    let mut sim = room(capsule, true);
    sim.objective_event("Capsule");
    sim.god = false;
    sim.fall_wound(Actor::Player(0), crate::gfcm::Effect::Dead, BodyPart::Torso, &mut Vec::new());
    run(&mut sim);
    assert_eq!(sim.mission_status().unwrap().outcome, Outcome::Failed(None));
}
