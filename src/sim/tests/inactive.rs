//! Teams that start inactive: what such a man is before a plan step wakes his team, and what
//! waking does.

use std::rc::Rc;

use super::characters::Npc;
use super::terrorist::{Mind, Orders};
use super::*;
use crate::collision::Params;
use crate::mission::{Alertness, Condition, Plan, Reaction, Stance, Step};

const WHERE: V3 = [0.0, 0.0, 300.0];

fn mind(route: Vec<Step>, reactions: Vec<Reaction>, team: usize) -> Mind {
    let orders = Orders { plan: Plan { route, ..Plan::default() }, reactions, ..Orders::default() };
    Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3).with_orders(team, Rc::new(orders))
}

fn man(at: V3, yaw: f32, name: &str, mind: Mind) -> Npc {
    Npc { pos: at, floor: at[1], yaw, stance: Some(Stance::Stand), name: name.into(), terrorist: true, mind: Some(mind), ..Default::default() }
}

/// An open floor, a player at `[0, 0, -350]` and a man facing him whose team, "Bus", starts inactive
fn waiting(npcs: Vec<Npc>) -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, npcs);
    sim.add_player([0.0, 0.0, -350.0]);
    sim.set_vehicle_rule(true);
    sim
}

fn sleeper(route: Vec<Step>, reactions: Vec<Reaction>) -> Npc {
    Npc { team_off: Some("Bus".into()), ..man(WHERE, 180.0, "Driver", mind(route, reactions, 0)) }
}

fn play(sim: &mut Sim, seconds: f32) -> Vec<Event> {
    let still = Input::default();
    (0..(seconds / TICK).round() as usize).flat_map(|_| sim.tick(&[still], TICK)).collect()
}

fn blast(sim: &mut Sim, at: V3) {
    let by = Occupant { slot: usize::MAX, joined: 0 };
    sim.blast(at, by, None, "Grenade", None, None, &mut Vec::new());
}

#[test]
fn the_rule_alone_makes_a_team_inactive() {
    let mut sim = waiting(vec![sleeper(Vec::new(), Vec::new())]);
    assert!(sim.npcs[0].inactive && !sim.npcs[0].in_play());
    sim.set_vehicle_rule(false);
    assert!(sim.npcs[0].in_play());
}

#[test]
fn a_new_round_puts_the_team_back_to_sleep() {
    let mut sim = waiting(vec![sleeper(Vec::new(), Vec::new())]);
    sim.mark_start();
    sim.activate_team("Bus", 0);
    assert!(sim.npcs[0].in_play());
    sim.new_round(3);
    assert!(sim.npcs[0].inactive);
}

#[test]
fn an_inactive_man_neither_sees_nor_thinks_nor_runs_his_plan() {
    let goal = [300.0, 0.0, 300.0];
    let mut sim = waiting(vec![sleeper(vec![Step::Move(goal)], Vec::new())]);
    let hp = sim.players[0].hp;
    play(&mut sim, 3.0);
    let m = sim.npcs[0].mind.as_ref().unwrap();
    assert_eq!((m.awareness, m.target, m.step), (0, None, 0));
    assert_eq!((sim.npcs[0].pos, sim.npcs[0].yaw, sim.players[0].hp), (WHERE, 180.0, hp));
}

#[test]
fn none_of_his_trigger_plans_is_tested() {
    let when = Reaction { name: "Now".into(), priority: 1, only: false, when: vec![Condition::Time(0.0)], plan: Plan::default() };
    let mut sim = waiting(vec![sleeper(Vec::new(), vec![when])]);
    let fired = play(&mut sim, 1.0).iter().any(|e| matches!(e, Event::Log(l) if l.contains("turns to")));
    assert!(!fired);
}

#[test]
fn he_is_deaf_to_his_teams_alarm_but_a_near_miss_is_kept() {
    let mut sim = waiting(vec![sleeper(Vec::new(), Vec::new())]);
    sim.make_aware(0, 2);
    assert_eq!(sim.npcs[0].mind.as_ref().unwrap().awareness, 0);
    sim.npcs[0].mind.as_mut().unwrap().near_miss = true;
    play(&mut sim, 0.5);
    assert!(sim.npcs[0].mind.as_ref().unwrap().near_miss);
}

#[test]
fn he_is_not_solid_not_sensed_not_a_target_and_not_one_left_to_search_for() {
    let mut sim = waiting(vec![sleeper(Vec::new(), Vec::new())]);
    assert!(sim.people_body(people::Who::Npc(0)).is_none());
    sim.gadgets.pucks.push(crate::gadget::Puck::sensor(WHERE, 0));
    assert_eq!(sim.sensed(0), Vec::<usize>::new());
    assert!(squad::sighting(&sim, [0.0, 160.0, 0.0], 0).is_none());
    assert!(!squad::terrorist_up(&sim, 0));
    sim.set_vehicle_rule(false);
    assert!(sim.people_body(people::Who::Npc(0)).is_some());
    assert_eq!(sim.sensed(0), vec![0]);
    assert!(squad::sighting(&sim, [0.0, 160.0, 0.0], 0).is_some());
    assert!(squad::terrorist_up(&sim, 0));
}

#[test]
fn a_blast_hurts_him_though_he_is_inactive_and_he_says_nothing() {
    let mut sim = waiting(vec![sleeper(Vec::new(), Vec::new())]);
    let mut ev = Vec::new();
    sim.blast([0.0, 50.0, 250.0], Occupant { slot: usize::MAX, joined: 0 }, None, "Grenade", None, None, &mut ev);
    assert!(sim.npcs[0].health.hp < crate::combat::Health::new().hp);
    assert!(!ev.iter().any(|e| matches!(e, Event::Sound { at: Some(at), .. } if *at == WHERE)), "{ev:?}");
}

#[test]
fn an_inactive_man_counts_as_a_living_terrorist() {
    let sim = waiting(vec![sleeper(Vec::new(), Vec::new())]);
    assert_eq!(squad::Squad::terrorists_up(&sim), 1);
}

#[test]
fn waking_makes_every_team_of_the_name_healthy_standing_and_slimmer() {
    let second = Npc { team_off: Some("Bus".into()), ..man([200.0, 0.0, 300.0], 0.0, "Mate", mind(Vec::new(), Vec::new(), 1)) };
    let other = Npc { team_off: Some("Van".into()), ..man([-200.0, 0.0, 300.0], 0.0, "Other", mind(Vec::new(), Vec::new(), 2)) };
    let mut sim = waiting(vec![sleeper(Vec::new(), Vec::new()), second, other]);
    sim.npcs[0].health.hp = 10.0;
    sim.npcs[0].health.wounds = 1;
    sim.npcs[0].stance = Some(Stance::Kneel);
    sim.activate_team("Bus", 0);
    assert!(sim.npcs[0].in_play() && sim.npcs[1].in_play() && !sim.npcs[2].in_play());
    let n = &sim.npcs[0];
    assert_eq!((n.health.hp, n.health.wounds, n.stance, n.pos), (crate::combat::Health::new().hp, 0, Some(Stance::Stand), WHERE));
    assert_eq!(sim.people_body(people::Who::Npc(0)).unwrap().0.radius, 35.0);
    assert!(sim.people_events.iter().any(|e| matches!(e, crate::telemetry::AiEvent::TeamWoken { team, by: 0, .. } if team == "Bus")));
    // An active team, or a name there is not, is passed over
    sim.npcs[1].health.hp = 10.0;
    sim.activate_team("Bus", 0);
    sim.activate_team("Nobody", 0);
    assert_eq!(sim.npcs[1].health.hp, 10.0);
}

#[test]
fn a_man_killed_before_the_waking_stays_down_and_unseen() {
    let second = Npc { team_off: Some("Bus".into()), ..man([200.0, 0.0, 300.0], 0.0, "Mate", mind(Vec::new(), Vec::new(), 0)) };
    let mut sim = waiting(vec![sleeper(Vec::new(), Vec::new()), second]);
    sim.npcs[0].health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: 0.0 };
    sim.npcs[0].health.hp = 0.0;
    sim.activate_team("Bus", 0);
    assert!(sim.npcs[0].inactive && sim.npcs[0].health.is_dead() && sim.npcs[1].in_play());
}

#[test]
fn a_plans_step_wakes_the_team_and_the_plan_goes_on_at_once() {
    let caller = man([300.0, 0.0, 300.0], 0.0, "Caller", mind(vec![Step::Activate("Bus".into()), Step::Move([-300.0, 0.0, -300.0])], Vec::new(), 1));
    let goal = [-200.0, 0.0, 300.0];
    let mut sim = waiting(vec![sleeper(vec![Step::Move(goal)], Vec::new()), caller]);
    let still = Input::default();
    sim.tick(&[still], TICK);
    // Woken in that tick, the caller already on its next step; the woken man thinks from the next
    assert!(sim.npcs[0].in_play());
    assert_eq!(sim.npcs[1].mind.as_ref().unwrap().step, 1);
    assert_eq!(sim.npcs[0].pos, WHERE);
    play(&mut sim, 1.0);
    assert_ne!(sim.npcs[0].pos, WHERE);
}

#[test]
fn a_snapshot_keeps_him_inactive_on_a_client() {
    use crate::net::proto::{Snapshot, ToClient};
    let sim = waiting(vec![sleeper(Vec::new(), Vec::new())]);
    let (bytes, _) = ToClient::Snapshot(Snapshot::capture(&sim, 1, 0, 0)).encode();
    let ToClient::Snapshot(back) = ToClient::decode(&bytes).unwrap() else { panic!("a snapshot") };
    let mut copy = waiting(vec![man(WHERE, 180.0, "Driver", mind(Vec::new(), Vec::new(), 0))]);
    back.apply(&mut copy, 0);
    assert!(copy.npcs[0].inactive);
}

// A game applies its rules before every tick, not once
#[test]
fn a_woken_team_stays_awake_as_the_games_rules_are_set_again_each_tick() {
    let mut sim = waiting(vec![sleeper(Vec::new(), Vec::new())]);
    sim.activate_team("Bus", 0);
    let rules = crate::recording::Rules { vehicles: true, ..Default::default() };
    for _ in 0..3 {
        rules.apply(&mut sim);
        sim.tick(&[Input::default()], TICK);
    }
    assert!(sim.npcs[0].in_play() && sim.npcs[0].woken);
}
