//! A bullet's stun (`Sim::bullet_stun`): the player's man, a teammate the AI plays, a terrorist and a hostage alike.

use std::rc::Rc;

use super::*;
use crate::collision::Params;
use crate::ecm::Stun;
use crate::gfcm::Effect;
use crate::mission::Alertness;
use crate::sim::original_ai::StunSource;
use crate::sim::bullet_stun::signed_degrees;
use crate::sim::terrorist::Mind;

const PLAYER: Actor = Actor::Player(0);
const MATE: Actor = Actor::Player(1);
const TERRORIST: Actor = Actor::Npc(0);
const HOSTAGE: Actor = Actor::Npc(1);
const ALL: [Actor; 4] = [PLAYER, MATE, TERRORIST, HOSTAGE];

/// The demo room with the player, a teammate, a terrorist and a hostage, under the rule
fn four() -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mind = Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3);
    let terrorist = characters::Npc { pos: [200.0, 0.0, 300.0], mind: Some(mind), ..Default::default() };
    let hostage = characters::Npc { pos: [-200.0, 0.0, 300.0], class: crate::equipment::MotionClass::Hostage, ..Default::default() };
    let mut sim = Sim::new(level, world, config, None, vec![terrorist, hostage]);
    sim.add_player([0.0, 0.0, -350.0]);
    sim.add_player([100.0, 0.0, -350.0]);
    sim.players[0].own = true;
    sim.players[1].ai_played = true;
    sim.bullet_stun = true;
    sim.stun_reaction = true;
    sim
}

fn hit(sim: &mut Sim, who: Actor, stun: Stun, effect: Effect) -> (Option<Effect>, Vec<Event>) {
    let mut ev = Vec::new();
    let (effect, _) = sim.bullet_stun_hit(who, combat::BodyPart::Torso, combat::Facing::Front, stun, Some(effect), &mut ev);
    (effect, ev)
}

/// Ticks with nobody doing anything
fn wait(sim: &mut Sim, seconds: f32) -> Vec<Event> {
    let still = Input { run: true, ..Input::default() };
    (0..(seconds / TICK).round() as usize).flat_map(|_| sim.tick(&[still, still], TICK)).collect()
}

/// Seconds each man stays at each level: (dazed, stunned at all)
fn lasts(who: Actor, stun: Stun) -> (f32, f32) {
    let mut sim = four();
    hit(&mut sim, who, stun, Effect::Nothing);
    let (mut dazed, mut any) = (0, 0);
    while sim.stun_level(who) > 0 && any < 1000 {
        dazed += u32::from(sim.stun_level(who) == 2);
        any += 1;
        wait(&mut sim, TICK);
    }
    (dazed as f32 * TICK, any as f32 * TICK)
}

#[test]
fn a_bullet_stuns_every_man_for_a_fifth_of_a_second_and_dazes_him_for_four_and_then_stuns() {
    for who in ALL {
        let (dazed, any) = lasts(who, Stun::Stunned);
        assert!(dazed == 0.0 && (any - 0.2).abs() < 1.5 * TICK, "{who:?}: {any}");
        let (dazed, any) = lasts(who, Stun::Dazed);
        assert!((dazed - 0.4).abs() < 1.5 * TICK && (any - 0.6).abs() < 2.5 * TICK, "{who:?}: {dazed} {any}");
    }
}

#[test]
fn a_weaker_stun_leaves_the_level_and_every_hit_writes_the_timer_anew() {
    for who in ALL {
        let mut sim = four();
        hit(&mut sim, who, Stun::Dazed, Effect::Nothing);
        hit(&mut sim, who, Stun::Stunned, Effect::Nothing);
        assert_eq!(sim.stun_level(who), 2, "{who:?}");
        // A hit that stuns nobody but wounds ends the running time: the level drops at once
        hit(&mut sim, who, Stun::Nothing, Effect::Wounded);
        wait(&mut sim, TICK);
        assert_eq!(sim.stun_level(who), 1, "{who:?}");
        // A hit that does nothing at all leaves the timer as it is
        let mut sim = four();
        hit(&mut sim, who, Stun::Dazed, Effect::Nothing);
        hit(&mut sim, who, Stun::Nothing, Effect::Nothing);
        wait(&mut sim, 2.0 * TICK);
        assert_eq!(sim.stun_level(who), 2, "{who:?}");
    }
}

#[test]
fn every_second_wounded_of_the_stun_chart_is_a_wound() {
    for who in ALL {
        let mut sim = four();
        let (first, _) = hit(&mut sim, who, Stun::Wounded, Effect::Nothing);
        assert_eq!((first, sim.stun_level(who)), (Some(Effect::Nothing), 2), "{who:?}");
        assert_eq!(hit(&mut sim, who, Stun::Wounded, Effect::Nothing).0, Some(Effect::Wounded), "{who:?}");
        // The count starts over
        assert_eq!(hit(&mut sim, who, Stun::Wounded, Effect::Nothing).0, Some(Effect::Nothing), "{who:?}");
        // One that comes with a health result counts but stays for the next without one
        assert_eq!(hit(&mut sim, who, Stun::Wounded, Effect::Wounded).0, Some(Effect::Wounded), "{who:?}");
        assert_eq!(hit(&mut sim, who, Stun::Wounded, Effect::Nothing).0, Some(Effect::Wounded), "{who:?}");
    }
}

#[test]
fn without_the_rule_a_bullet_stuns_nobody() {
    for who in ALL {
        let mut sim = four();
        sim.bullet_stun = false;
        let (effect, ev) = hit(&mut sim, who, Stun::Wounded, Effect::Nothing);
        assert_eq!((effect, sim.stun_level(who), ev.len()), (Some(Effect::Nothing), 0, 0), "{who:?}");
    }
}

#[test]
fn a_stunned_man_fires_nothing_reloads_nothing_and_takes_no_grenade_out() {
    for slot in [0, 1] {
        let mut sim = four();
        sim.npcs.clear();
        sim.players[slot].ammo = 10;
        let mut inputs = [Input::default(); 2];
        inputs[slot] = Input { fire: true, reload: true, grenade: true, ..Input::default() };
        hit(&mut sim, Actor::Player(slot), Stun::Dazed, Effect::Nothing);
        let ev: Vec<Event> = (0..15).flat_map(|_| sim.tick(&inputs, TICK)).collect();
        let p = &sim.players[slot];
        assert!(!ev.iter().any(|e| matches!(e, Event::Shot { .. })), "slot {slot}");
        assert_eq!((p.ammo, p.reload_until.is_some(), p.equipped_grenade), (10, false, false), "slot {slot}");
        // Once it is over, the held trigger fires
        inputs[slot] = Input { fire: true, ..Input::default() };
        let ev: Vec<Event> = (0..60).flat_map(|_| sim.tick(&inputs, TICK)).collect();
        assert!(ev.iter().any(|e| matches!(e, Event::Shot { .. })) && sim.players[slot].ammo < 10, "slot {slot}");
    }
}

#[test]
fn a_grenade_drawn_back_is_not_let_go_by_a_stun() {
    for slot in [0, 1] {
        let mut sim = four();
        sim.npcs.clear();
        let mut inputs = [Input::default(); 2];
        inputs[slot] = Input { grenade: true, ..Input::default() };
        sim.tick(&inputs, TICK);
        inputs[slot] = Input { fire: true, ..Input::default() };
        for _ in 0..10 {
            sim.tick(&inputs, TICK);
        }
        let had = sim.players[slot].grenades_left;
        hit(&mut sim, Actor::Player(slot), Stun::Stunned, Effect::Nothing);
        for _ in 0..90 {
            sim.tick(&inputs, TICK);
            // Let go just before he is himself again, so that no new throw starts
            inputs[slot].fire = sim.players[slot].stunned_until > sim.time + 2.0 * TICK;
        }
        assert_eq!((sim.players[slot].grenades_left, sim.thrown.len()), (had, 0), "slot {slot}");
    }
}

#[test]
fn a_stunned_man_s_spread_is_eight_times_as_wide_and_he_still_walks() {
    for slot in [0, 1] {
        let run = |stunned: bool| {
            let mut sim = four();
            sim.npcs.clear();
            if stunned {
                sim.players[slot].dazed_until = 100.0;
                sim.players[slot].stunned_until = 100.0;
            }
            let at = sim.players[slot].player.pos;
            let mut inputs = [Input::default(); 2];
            inputs[slot] = Input { forward: true, ..Input::default() };
            for _ in 0..30 {
                sim.tick(&inputs, TICK);
            }
            (sim.players[slot].aim.to, dist3(at, sim.players[slot].player.pos))
        };
        let ((plain, went), (stunned, still_went)) = (run(false), run(true));
        assert!((stunned / plain - 8.0).abs() < 1e-3, "slot {slot}: {stunned} against {plain}");
        assert!(went > 10.0 && (went - still_went).abs() < 1e-3, "slot {slot}: {went} {still_went}");
    }
}

#[test]
fn a_dazed_man_is_kicked_fifteen_to_twenty_degrees_each_way_and_a_wounded_one_twenty_to_thirty() {
    use combat::{BodyPart::*, Facing::*};
    // (side, part) -> the signs of the turn (right is 1) and of the look up
    let signs = [(Front, Torso, -1.0, 1.0), (Left, Head, -1.0, 1.0), (Front, Abdomen, -1.0, -1.0), (Left, LeftLeg, -1.0, -1.0),
        (Back, Torso, 1.0, 1.0), (Right, LeftArm, 1.0, 1.0), (Back, RightLeg, 1.0, -1.0), (Right, Abdomen, 1.0, -1.0)];
    for (from, part, right, up) in signs {
        for (stun, effect, least, most) in [(Stun::Dazed, Effect::Nothing, 15.0, 20.0), (Stun::Nothing, Effect::Wounded, 20.0, 30.0), (Stun::Stunned, Effect::Wounded, 20.0, 30.0), (Stun::Dazed, Effect::Wounded, 15.0, 20.0)] {
            for who in ALL {
                let mut sim = four();
                let turned = |sim: &Sim| match who {
                    Actor::Player(i) => (-signed_degrees(sim.players[i].look.0), signed_degrees(sim.players[i].look.1)),
                    Actor::Npc(i) => (signed_degrees(quantize(sim.npcs[i].yaw)), 0.0),
                };
                let mut ev = Vec::new();
                sim.bullet_stun_hit(who, part, from, stun, Some(effect), &mut ev);
                let (yaw, pitch) = turned(&sim);
                let kicked = |v: f32, sign: f32| (least - 0.1..most + 0.1).contains(&(v * sign));
                assert!(kicked(yaw, right), "{who:?} {from:?} {part:?} {stun:?}: {yaw}");
                if let Actor::Player(i) = who {
                    assert!(kicked(pitch, up), "{who:?} {from:?} {part:?} {stun:?}: {pitch}");
                    // His screen is told
                    let kick = ev.iter().find_map(|e| match e { Event::Stunned { player, kick, .. } if *player == i => Some(*kick), _ => None }).unwrap();
                    assert!((kick[0] + yaw).abs() < 0.1 && (kick[1] - pitch).abs() < 0.1, "{kick:?} {yaw} {pitch}");
                }
            }
        }
    }
    // A stun with no daze and no wound kicks nobody
    for who in ALL {
        let mut sim = four();
        hit(&mut sim, who, Stun::Stunned, Effect::Nothing);
        assert_eq!((sim.players[0].look, sim.players[1].look, sim.npcs[0].yaw, sim.npcs[1].yaw), ((0, 0), (0, 0), 0.0, 0.0), "{who:?}");
    }
}

#[test]
fn the_flinch_is_a_dazed_man_s_or_a_wound_s_without_a_stun() {
    let mut sim = four();
    let flinch = |sim: &mut Sim, stun, effect| {
        let mut ev = Vec::new();
        sim.players[0].stunned_until = 0.0;
        sim.players[0].dazed_until = 0.0;
        sim.bullet_stun_hit(PLAYER, combat::BodyPart::LeftArm, combat::Facing::Front, stun, Some(effect), &mut ev).1
    };
    assert_eq!(flinch(&mut sim, Stun::Stunned, Effect::Nothing), None);
    assert_eq!(flinch(&mut sim, Stun::Stunned, Effect::Wounded), None);
    assert_eq!(flinch(&mut sim, Stun::Dazed, Effect::Nothing), Some("thwu_la"));
    assert_eq!(flinch(&mut sim, Stun::Nothing, Effect::Wounded), Some("thwu_la"));
    assert_eq!(flinch(&mut sim, Stun::Nothing, Effect::Nothing), None);
    // Crouched, the team's low motions; a terrorist's are his own; sitting, its one; in a chair, none
    sim.players[0].player.crouched = true;
    assert_eq!(flinch(&mut sim, Stun::Dazed, Effect::Nothing), Some("thwc_bf"));
    use crate::equipment::MotionClass;
    use crate::mission::Stance;
    for (class, stance, motion) in [(MotionClass::Terrorist, Stance::Kneel, Some("rhwc_bf")), (MotionClass::Terrorist2, Stance::Squat, Some("rhwc_bf")),
        (MotionClass::Hostage, Stance::Cower, Some("thwc_bf")), (MotionClass::Terrorist, Stance::Sit, Some("thws_1")), (MotionClass::Terrorist, Stance::SitInChair, None),
        (MotionClass::Terrorist, Stance::Stand, Some("thwu_la"))] {
        let mut sim = four();
        sim.npcs[0].class = class;
        sim.npcs[0].stance = Some(stance);
        let mut ev = Vec::new();
        let got = sim.bullet_stun_hit(TERRORIST, combat::BodyPart::LeftArm, combat::Facing::Front, Stun::Dazed, Some(Effect::Nothing), &mut ev).1;
        assert_eq!(got, motion, "{class:?} {stance:?}");
    }
}

#[test]
fn a_bullet_into_a_man_plays_only_the_flinch_the_stun_allows() {
    for (stun, effect, plays) in [(Stun::Stunned, Effect::Nothing, false), (Stun::Stunned, Effect::Wounded, false), (Stun::Dazed, Effect::Nothing, true), (Stun::Nothing, Effect::Wounded, true), (Stun::Nothing, Effect::Nothing, false)] {
        for i in [0, 1] {
            let mut sim = four();
            let at = sim.npcs[i].pos;
            let bullet = combat::Hit { part: combat::BodyPart::Torso, facing: combat::Facing::Front, distance: 100.0, point: at, zone: 2 };
            sim.bullet_into_npc(i, &bullet, Some(effect), stun, &mut Vec::new());
            let reacting = matches!(sim.npcs[i].health.state, combat::NpcState::Reacting { .. });
            assert_eq!(reacting, plays, "man {i} {stun:?} {effect:?}: {:?}", sim.npcs[i].health.state);
        }
        for victim in [0, 1] {
            let mut sim = four();
            let (part, from, at) = (combat::BodyPart::Torso, combat::Facing::Front, sim.players[victim].player.pos);
            let effect = sim.player_bullet_stun(victim, part, from, stun, Some(effect), &mut Vec::new());
            let amount = sim.player_bullet_damage(victim, effect, part);
            sim.hurt_player_by(victim, None, amount, at, Wound::Shot(part, from), None, Cause::Terrorist, effect, &mut Vec::new());
            assert_eq!(sim.players[victim].hit.is_some(), plays, "player {victim} {stun:?} {effect:?}");
        }
    }
}

#[test]
fn a_stunned_terrorist_fires_nothing_and_counts_no_round_then_fights_on() {
    let mut sim = four();
    sim.npcs.truncate(1);
    sim.npcs[0].pos = [0.0, 0.0, 300.0];
    sim.npcs[0].yaw = 180.0;
    sim.god = true;
    let shots = |ev: &[Event]| ev.iter().filter(|e| matches!(e, Event::CharacterShot { .. })).count();
    let ammo = sim.npcs[0].mind.as_ref().unwrap().ammo;
    let now = sim.time;
    let m = sim.npcs[0].mind.as_mut().unwrap();
    (m.stun_level, m.stun_ends, m.stun_source) = (1, now + 3.0, StunSource::Flash);
    assert_eq!(shots(&wait(&mut sim, 2.9)), 0, "the flash's stun holds his fire as a bullet's does");
    assert_eq!(sim.npcs[0].mind.as_ref().unwrap().ammo, ammo);
    assert!(shots(&wait(&mut sim, 6.0)) > 0, "then he fights on");
}

#[test]
fn a_stunned_man_works_no_door() {
    for slot in [0, 1] {
        let run = |stunned: bool| {
            let level = Rc::new(crate::demo::map());
            let world = CollisionWorld::floor_with_door(0.0, 3000.0, &[], ([-50.0, 0.0, -2.0], [50.0, 200.0, 2.0]));
            let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
            let mut sim = Sim::new(level, world, config, None, Vec::new());
            sim.add_player([0.0, 0.0, 60.0]);
            sim.add_player([0.0, 0.0, 60.0]);
            sim.bullet_stun = true;
            if stunned {
                hit(&mut sim, Actor::Player(slot), Stun::Dazed, Effect::Nothing);
            }
            let mut inputs = [Input::default(); 2];
            inputs[slot] = Input { use_key: true, ..Input::default() };
            let ev = sim.tick(&inputs, TICK);
            ev.iter().any(|e| matches!(e, Event::Log(l) if l.contains("door"))) || sim.players[slot].message.0.contains("DOOR")
        };
        assert!(run(false), "slot {slot}: the press reaches the door");
        assert!(!run(true), "slot {slot}");
    }
}
