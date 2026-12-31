//! The small rules of the original's AI and voices (`Sim::stock_ai_leftovers`): what is heard of a reload and of a body's
//! fall, what a cry and a voice are, and how a tired man moves. Each the same for the man played, the AI's men and one
//! watched, and nothing of them without the rule.

use std::rc::Rc;

use super::*;
use crate::collision::{CollisionWorld, Params};
use crate::sim::hearing::{Heard, Kind, Side};
use crate::mission::Alertness;
use crate::sim::aim::MP5K;
use crate::sim::terrorist::Mind;

/// A terrorist 300 ahead of the middle of the box room, facing `yaw`, and the player 350 behind it, with the original's
/// hearing and the rule as `rule` says
fn standoff(rule: bool, yaw: f32) -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let npc = characters::Npc {
        pos: [0.0, 0.0, 300.0], floor: 0.0, yaw, stance: Some(crate::mission::Stance::Stand), terrorist: true,
        mind: Some(Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3)),
        ..Default::default()
    };
    let mut sim = Sim::new(level, world, config, None, vec![npc]);
    sim.add_player([0.0, 0.0, -350.0]);
    (sim.original_hearing, sim.stock_ai_leftovers, sim.god) = (true, rule, true);
    sim
}

/// What was heard of `kind` since the terrorists last listened, gathered over `ticks` ticks of `input`
fn heard(sim: &mut Sim, ticks: usize, input: &[Input], want: impl Fn(&Heard) -> bool) -> Vec<Heard> {
    let mut out = Vec::new();
    for _ in 0..ticks {
        sim.tick(input, TICK);
        out.extend(sim.heard.iter().filter(|h| want(h)).copied());
    }
    out
}

#[test]
fn a_terrorists_reload_is_a_combat_noise_as_it_starts() {
    for rule in [false, true] {
        let mut sim = standoff(rule, 180.0);
        // No line of the list of sounds: the program's own reach for it
        sim.ranges.clear();
        let m = sim.npcs[0].mind.as_mut().unwrap();
        (m.ammo, m.magazines) = (1, 1);
        let got = heard(&mut sim, 600, &[Input::default()], |h| h.kinds == Kind::Combat.bit() && h.by == Some(0));
        assert_eq!(sim.npcs[0].mind.as_ref().unwrap().magazines, 0, "it reloaded");
        let seen: Vec<(Side, f32, f32)> = got.iter().map(|h| (h.side, h.min, h.max)).collect();
        assert_eq!(seen, if rule { vec![(Side::Terrorist, 500.0, 2000.0)] } else { Vec::new() }, "rule {rule}");
    }
}

#[test]
fn an_ai_operatives_reload_is_combat_alone_and_the_one_a_player_controls_is_as_before() {
    let old = Kind::Environment.bit() | Kind::Combat.bit() | Kind::Footstep.bit();
    for (rule, ai, kinds) in [(false, false, old), (false, true, old), (true, false, old), (true, true, Kind::Combat.bit())] {
        // By its key, and as a gun with an empty magazine fires
        for by_key in [true, false] {
            let mut sim = standoff(rule, 0.0);
            (sim.players[0].ai_played, sim.players[0].ammo) = (ai, if by_key { 1 } else { 0 });
            let press = Input { reload: by_key, fire: !by_key, ..Default::default() };
            sim.tick(&[press], TICK);
            assert!(sim.players[0].reload_until.is_some(), "he reloads");
            // What the terrorist behind whom it is made took of it: before the rule an empty gun's own reload was not told at all
            let m = sim.npcs[0].mind.as_ref().unwrap();
            let want = if by_key || rule { kinds } else { 0 };
            assert_eq!((m.heard_kinds, !m.known.is_empty()), (want, want == Kind::Combat.bit()), "rule {rule}, ai {ai}, key {by_key}");
        }
    }
}

const BT02: &str = "data/map/bt02/bt02.map";
const BT02_FEET: V3 = [33270.0, 33114.0, 32592.0];

/// BT02 with the player on a floor of it, its terrorists gone, and the rule as `rule` says
fn on_a_level(rule: bool) -> Option<Sim> {
    let model = "data/character/team_hrt/blue_M_a.CRP";
    if !std::path::Path::new(BT02).exists() || !std::path::Path::new(model).exists() {
        assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and {BT02} or {model} is missing");
        println!("skipped: no {BT02}");
        return None;
    }
    let setup = crate::net::proto::Setup { map: BT02.to_string(), model: model.to_string(), mission: None, respawn: false, ..crate::net::lab::demo_setup() };
    let mut sim = crate::net::setup::build_sim(&setup).expect("the level builds");
    assert_eq!(sim.add_player(BT02_FEET), Some(0));
    sim.npcs.clear();
    (sim.original_hearing, sim.stock_ai_leftovers, sim.god) = (true, rule, false);
    Some(sim)
}

/// The noises of bodies reaching the floor over four seconds of `sim`
fn thuds(sim: &mut Sim) -> Vec<(Side, Option<usize>, f32, f32)> {
    let input = vec![Input::default(); sim.players.len()];
    heard(sim, 240, &input, |h| h.kinds == Kind::Combat.bit() && h.min >= 400.0).iter().map(|h| (h.side, h.by, h.min, h.max)).collect()
}

fn down(sim: &Sim, at: V3) -> characters::Npc {
    characters::Npc { pos: [at[0], at[1] + 100.0, at[2]], floor: at[1], scale: [1.0; 3], health: crate::combat::Health { state: crate::combat::NpcState::Dead { motion: "thdu_1", start: sim.time }, ..Default::default() }, ..Default::default() }
}

#[test]
fn a_bodys_fall_is_heard_once_as_its_head_reaches_the_floor() {
    for rule in [false, true] {
        let Some(mut sim) = on_a_level(rule) else { return };
        let mate = sim.add_player(BT02_FEET).expect("a second man");
        sim.players[mate].ai_played = true;
        sim.npcs = vec![down(&sim, BT02_FEET)];
        sim.strike_dead(0);
        sim.strike_dead(mate);
        // Onto their backs, a fall whose head comes all the way down on this skeleton
        for p in &mut sim.players {
            p.hit.as_mut().expect("struck").motion = "thdu_1";
        }
        // Not at the start of the fall: the head comes down first
        sim.tick(&[Input::default(), Input::default()], TICK);
        assert!(sim.heard.iter().all(|h| h.kinds != Kind::Combat.bit()), "{:?}", sim.heard);
        let mut got = thuds(&mut sim);
        if !rule {
            assert!(got.is_empty(), "{got:?}");
            continue;
        }
        let sides: Vec<(Side, Option<usize>)> = got.iter().map(|g| (g.0, g.1)).collect();
        assert_eq!(sides.len(), 3, "once each: {got:?}");
        assert_eq!(sides.iter().filter(|s| **s == (Side::Operative, None)).count(), 2, "{got:?}");
        assert_eq!(sides.iter().filter(|s| **s == (Side::Terrorist, Some(0))).count(), 1, "{got:?}");
        // The reach is the floor's sound's own line
        let floor = sim.floor_surface(BT02_FEET).and_then(crate::stp::body_fall_sound).expect("a floor with a body's sound");
        let line = sim.ranges[&floor.to_ascii_lowercase()];
        assert!(got.iter().all(|g| (g.2, g.3) == line), "{floor} {line:?}: {got:?}");
    }
}

#[test]
fn no_floor_no_hostage_and_no_man_who_took_his_own_life_is_heard_falling() {
    use crate::sim::rules::{MissionRules, Role};
    for who in ["a hostage", "no floor", "KillSelf", "a body that lay there"] {
        let Some(mut sim) = on_a_level(true) else { return };
        sim.players[0].active = false;
        let mut body = down(&sim, BT02_FEET);
        match who {
            "a hostage" => sim.rules = Some(Box::new(MissionRules::new(crate::mission::Kind::default(), Default::default(), vec![Role::Hostage], None))),
            "no floor" => body.floor += 5000.0,
            "KillSelf" => {
                (body.health, body.mind) = (Default::default(), Some(Mind::new(Alertness::Bored, 0.4, 0.3, 4000.0, MP5K, 30, 3)));
            }
            _ => body.health.state = crate::combat::NpcState::Dead { motion: "thdu_1", start: -1000.0 },
        }
        sim.npcs = vec![body];
        if who == "KillSelf" {
            sim.kill_team(0, 0, &mut Vec::new());
            assert!(sim.npcs[0].health.is_dead());
        }
        let got = thuds(&mut sim);
        assert!(got.is_empty(), "{who}: {got:?}");
    }
}

#[test]
fn only_a_wound_is_cried_and_the_dead_are_silent() {
    use crate::combat::{HitResult, NpcState};
    use crate::gfcm::Effect;
    let down = NpcState::Dead { motion: "thdu_1", start: 0.0 };
    // What the hit did, how the man stands after it and his wounds; the cry by the older rules and by this one
    let cases = [
        (Effect::Nothing, crate::combat::Health::default().state, 0, Some("_wnd"), None),
        (Effect::Wounded, crate::combat::Health::default().state, 1, Some("_wnd"), Some("_wnd")),
        (Effect::Incapacitated, down, 0, Some("_inc"), Some("_inc")),
        (Effect::Wounded, down, 3, Some("_inc"), Some("_inc")),
        (Effect::Wounded, down, 10, Some("_inc"), None),
        (Effect::Dead, down, 0, Some("_inc"), None),
    ];
    for (effect, state, wounds, older, newer) in cases {
        for rule in [false, true] {
            let mut sim = standoff(rule, 0.0);
            (sim.npcs[0].health.state, sim.npcs[0].health.wounds) = (state, wounds);
            let result = if sim.npcs[0].health.is_dead() { HitResult::Killed } else { HitResult::Injured };
            let (mut ev, killed) = (Vec::new(), result == HitResult::Killed);
            sim.hurt_cry(0, Some(effect), result, killed, None, &mut ev);
            let want = if rule { newer } else { older };
            let cried: Vec<&str> = ev.iter().filter_map(|e| if let crate::sim::Event::Sound { name, .. } = e { Some(name.as_str()) } else { None }).collect();
            assert_eq!(cried.len(), usize::from(want.is_some()), "rule {rule} {effect:?} {wounds}: {cried:?}");
            assert!(want.is_none_or(|w| cried[0].contains(w)), "rule {rule} {effect:?} {wounds}: {cried:?}");
            let speech = sim.heard.iter().filter(|h| h.kinds == Kind::Speech.bit() && h.by == Some(0)).count();
            assert_eq!(speech, cried.len(), "rule {rule} {effect:?} {wounds}");
        }
    }
}

#[test]
fn an_ai_operative_cries_as_wounded_from_the_first_wound_and_the_one_a_player_controls_cries_nothing() {
    use crate::sim::{Cause, Wound};
    use crate::voice::HitState;
    for (rule, ai, amount) in [(false, false, 5.0), (false, true, 5.0), (false, true, 0.0), (true, false, 5.0), (true, true, 5.0), (true, true, 0.0), (true, true, f32::MAX)] {
        let mut sim = standoff(rule, 0.0);
        sim.god = false;
        sim.players[0].ai_played = ai;
        let at = sim.players[0].player.pos;
        sim.hurt_player(0, None, amount, at, Wound::Shot(crate::combat::BodyPart::Torso, crate::combat::Facing::Front), Cause::Terrorist, &mut Vec::new());
        let speech = sim.heard.iter().filter(|h| h.kinds == Kind::Speech.bit() && h.side == Side::Operative).count();
        assert_eq!(speech, usize::from(!rule || (ai && amount > 0.0)), "rule {rule}, ai {ai}, {amount}");
        let want = match (amount, rule) {
            (0.0, _) => None,
            (f32::MAX, _) => Some(HitState::Incapacitated),
            (_, false) => Some(HitState::Whole),
            (_, true) => Some(HitState::Wounded),
        };
        assert_eq!(sim.hits_taken.first().map(|h| h.1), want, "rule {rule}, ai {ai}, {amount}");
    }
}

#[test]
fn a_hostages_cry_is_in_the_voice_of_its_actor_files_sex() {
    use crate::combat::HitResult;
    use crate::sim::rules::{MissionRules, Role};
    for (rule, female, start) in [(false, true, "English/hm_"), (true, true, "English/hf_"), (true, false, "English/hm_")] {
        let mut sim = standoff(rule, 0.0);
        sim.rules = Some(Box::new(MissionRules::new(crate::mission::Kind::default(), Default::default(), vec![Role::Hostage], None)));
        sim.npcs[0].female = female;
        let mut ev = Vec::new();
        sim.hurt_cry(0, Some(crate::gfcm::Effect::Wounded), HitResult::Injured, false, None, &mut ev);
        let [crate::sim::Event::Sound { name, .. }] = &ev[..] else { panic!("{}", ev.len()) };
        assert!(name.starts_with(start) && name[start.len()..].starts_with("wnd"), "rule {rule}, female {female}: {name}");
    }
}

/// How far the man played walks in a second, tired or not
fn walked(rule: bool, fatigued: bool) -> f32 {
    let mut sim = standoff(rule, 0.0);
    sim.npcs.clear();
    sim.players[0].fatigued = fatigued;
    let forward = Input { forward: true, ..Default::default() };
    for _ in 0..60 {
        sim.tick(&[forward], TICK);
    }
    let from = sim.players[0].player.pos;
    for _ in 0..60 {
        sim.tick(&[forward], TICK);
    }
    let to = sim.players[0].player.pos;
    (to[0] - from[0]).hypot(to[2] - from[2])
}

#[test]
fn a_tired_man_is_slower_by_a_twentieth_and_a_restart_leaves_him_tired() {
    assert!(walked(true, false) > 1.0, "he walks");
    for (rule, fatigued, want) in [(false, true, 1.0), (true, false, 1.0), (true, true, 1.0 / 1.05)] {
        let ratio = walked(rule, fatigued) / walked(rule, false);
        assert!((ratio - want).abs() < 0.002, "rule {rule}, tired {fatigued}: {ratio}");
    }
    let mut sim = standoff(true, 0.0);
    sim.players[0].fatigued = true;
    sim.mark_start();
    sim.restart_scene(3);
    assert!(sim.players[0].fatigued);
}
