//! The idle life in the sim (`Sim::idle_life`): a teammate the AI plays fidgets, and is hit where the fidget has him; the man
//! a human plays is left to the drawing.

use std::path::Path;
use std::rc::Rc;

use super::*;
use crate::collision::Params;

/// The demo room with the player's man and a teammate the AI plays, both left standing for `seconds`
fn stood(rule: bool, seconds: f32) -> Option<Sim> {
    let characters = characters::Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc")?;
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, Some(characters), Vec::new());
    sim.add_player([0.0, 0.0, -350.0]);
    sim.add_player([100.0, 0.0, -350.0]);
    sim.players[0].own = true;
    sim.players[1].ai_played = true;
    sim.idle_life = rule;
    for _ in 0..(seconds / TICK).round() as usize {
        sim.tick(&[Input::default(), Input::default()], TICK);
    }
    Some(sim)
}

#[test]
fn a_teammate_left_standing_fidgets_and_is_posed_so_and_the_players_man_is_not() {
    // The longest wait is 562 frames of 30 to the second; the shortest 320
    let (Some(on), Some(off)) = (stood(true, 8.0), stood(false, 8.0)) else { return };
    assert_eq!(on.players[1].fidget.shown().map(|s| s.motion), Some(idle_life::REST));
    assert_eq!(on.players[0].fidget.shown(), None);
    assert_eq!(off.players[1].fidget.shown(), None);
    // At rest his body is the rest motion's, not the carry's alone, and a hit is judged on that pose
    let bones = |s: &Sim, slot: usize| s.hit_pose(slot).unwrap().0.iter().map(|b| b.pos).collect::<Vec<_>>();
    assert_ne!(bones(&on, 1), bones(&off, 1));
    assert_eq!(bones(&on, 0), bones(&off, 0));
    let mut on = on;
    let fidgeted = (0..(20.0 / TICK) as usize).any(|_| {
        on.tick(&[Input::default(), Input::default()], TICK);
        on.players[1].fidget.shown().is_some_and(|s| !s.looping)
    });
    assert!(fidgeted);
}

/// The demo room with the player's man far off and behind cover of nothing, and a bored terrorist standing with no gun
fn smoker(rule: bool) -> Option<Sim> {
    use crate::mission::{Alertness, Stance};
    let characters = characters::Characters::load(Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc")?;
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 11, culling: true };
    let mind = crate::sim::terrorist::Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3);
    let man = characters::Npc { pos: [200.0, 0.0, 300.0], stance: Some(Stance::Stand), terrorist: true, class: crate::equipment::MotionClass::Terrorist, mind: Some(mind), ..Default::default() };
    let mut sim = Sim::new(level, world, config, Some(characters), vec![man]);
    sim.idle_life = rule;
    Some(sim)
}

/// Ticks until the terrorist is as `is` says, at most an hour of them
fn until(sim: &mut Sim, mut is: impl FnMut(&Sim) -> bool) -> bool {
    (0..(3600.0 / TICK) as usize).any(|_| {
        sim.tick(&[], TICK);
        is(sim)
    })
}

#[test]
fn a_bored_terrorist_smokes_is_posed_so_and_throws_it_away_when_roused() {
    let Some(mut sim) = smoker(true) else { return };
    assert!(until(&mut sim, |s| s.npcs[0].habits.prop() == Some(idle_habits::Prop::Cigarette)), "he lights up");
    let head = |s: &Sim| {
        let chars = s.characters.as_ref().unwrap();
        chars.bones(&s.npcs[0], s.time, s.fall_clock(), 0.0).unwrap().iter().map(|b| b.pos).collect::<Vec<_>>()
    };
    let smoking = head(&sim);
    let mut plain = sim.npcs[0].clone();
    plain.habits = Default::default();
    let chars = sim.characters.as_ref().unwrap();
    let without: Vec<V3> = chars.bones(&plain, sim.time, sim.fall_clock(), 0.0).unwrap().iter().map(|b| b.pos).collect();
    assert_ne!(smoking, without);
    assert!(!sim.smoke_puffs.is_empty(), "the tip smokes");
    sim.npcs[0].mind.as_mut().unwrap().alertness = crate::mission::Alertness::Alert;
    sim.tick(&[], TICK);
    assert_eq!(sim.npcs[0].habits.prop(), None);
    assert_eq!(sim.thrown_props.iter().map(|t| t.prop).collect::<Vec<_>>(), [idle_habits::Prop::Cigarette]);
    // It is gone after 1.2 s
    for _ in 0..(1.3 / TICK) as usize {
        sim.tick(&[], TICK);
    }
    assert!(sim.thrown_props.is_empty());
}

#[test]
fn without_the_rule_he_holds_nothing() {
    let Some(mut sim) = smoker(false) else { return };
    for _ in 0..(120.0 / TICK) as usize {
        sim.tick(&[], TICK);
    }
    assert_eq!(sim.npcs[0].habits, Default::default());
}

/// Two bored terrorists with no gun standing together, and an operative `near` them or nowhere
fn pair(near: bool) -> Option<Sim> {
    let mut sim = smoker(true)?;
    let mut second = sim.npcs[0].clone();
    second.pos = [300.0, 0.0, 300.0];
    sim.npcs.push(second);
    if near {
        sim.add_player([200.0, 0.0, -300.0]);
    }
    Some(sim)
}

fn line(sim: &Sim, i: usize) -> Option<&'static str> {
    sim.npcs[i].habits.shown().filter(|s| !s.looping && s.motion.starts_with("tib_t")).map(|s| s.motion)
}

#[test]
fn two_terrorists_talk_in_turn_and_never_at_once() {
    let Some(mut sim) = pair(false) else { return };
    assert!(until(&mut sim, |s| !s.talks.is_empty()), "they get talking");
    let mut spoke = [false; 2];
    let done = until(&mut sim, |s| {
        let lines = [line(s, 0), line(s, 1)];
        assert!(lines.iter().flatten().count() <= 1, "{lines:?}");
        for (i, l) in lines.iter().enumerate() {
            spoke[i] |= l.is_some();
        }
        s.talks.is_empty()
    });
    assert!(done, "and the talk ends");
    assert_eq!(spoke, [true; 2]);
}

#[test]
fn with_an_operative_near_no_talk_begins() {
    let Some(mut sim) = pair(true) else { return };
    for _ in 0..(600.0 / TICK) as usize {
        sim.tick(&[Input::default()], TICK);
        assert!(sim.talks.is_empty());
    }
    assert!(sim.npcs.iter().all(|n| n.mind.as_ref().is_some_and(|m| m.alertness == crate::mission::Alertness::Bored)), "they stayed bored");
}

#[test]
fn a_cigarette_delays_nothing_he_does_when_an_operative_comes_into_view() {
    // Two men at the same point of the same cigarette, one with it put out of the game
    let ticks = |smoking: bool| {
        let mut sim = smoker(true)?;
        assert!(until(&mut sim, |s| s.npcs[0].habits.prop() == Some(idle_habits::Prop::Cigarette)));
        if !smoking {
            sim.idle_life = false;
            sim.npcs[0].habits = Default::default();
        }
        sim.npcs[0].yaw = 180.0;
        sim.add_player([200.0, 0.0, -300.0]);
        let mut n = 0;
        assert!(until(&mut sim, |s| {
            n += 1;
            s.npcs[0].aiming
        }), "he raises his gun");
        Some(n)
    };
    let (Some(with), Some(without)) = (ticks(true), ticks(false)) else { return };
    assert_eq!(with, without);
}
