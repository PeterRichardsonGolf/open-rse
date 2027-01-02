//! Blasts and throws by the original's rules (`Sim::blast_rules`).

use std::rc::Rc;

use super::*;
use crate::collision::Params;
use crate::door::{Breaking, Toughness};
use crate::equipment::GrenadeDef;
use crate::sim::two_rooms_fixture;

fn config() -> Config {
    Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true }
}

/// A floor and a shut door of `toughness` across z = 0, a man behind it at z = +60, under the rule or not, or
/// none without the game's explosion chart
fn behind_a_door(toughness: Toughness, rules: bool) -> Option<Sim> {
    if !std::path::Path::new("data/kit/ecm.txt").exists() {
        eprintln!("SKIPPED: no game data");
        return None;
    }
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::floor_with_door(0.0, 3000.0, &[], ([-50.0, 0.0, -2.0], [50.0, 200.0, 2.0]));
    let mut sim = Sim::new(level, world, config(), None, Vec::new());
    sim.add_player([0.0, 0.0, 60.0]);
    sim.blast_rules = rules;
    sim.door_breaking = vec![Breaking { toughness, half_thin: 2.0, scale: (1.0, 25.0), ..Breaking::default() }];
    Some(sim)
}

const NEAR_SIDE: V3 = [0.0, 100.0, -60.0];

/// A frag in front of the door, thrown by `by`: whether the man behind it was hurt
fn frag_by(sim: &mut Sim, by: Occupant) -> bool {
    let mut ev = Vec::new();
    sim.blast(NEAR_SIDE, by, None, "Grenade", None, None, &mut ev);
    sim.players[0].hp < PLAYER_HP
}

/// No player's slot: a terrorist's
const TERRORIST: Occupant = Occupant { slot: usize::MAX, joined: 0 };

#[test]
fn a_frag_reaches_a_man_behind_a_shut_door_that_can_be_destroyed_and_not_one_behind_an_indestructible_one() {
    for by_player in [true, false] {
        let Some(mut sim) = behind_a_door(Toughness::Heavy, true) else { return };
        let by = if by_player { sim.occupant(0) } else { TERRORIST };
        assert!(frag_by(&mut sim, by), "heavy, by a player: {by_player}");
        for toughness in [Toughness::Indestructible] {
            let mut sim = behind_a_door(toughness, true).unwrap();
            assert!(!frag_by(&mut sim, by), "{toughness:?}, by a player: {by_player}");
        }
        let mut sim = behind_a_door(Toughness::ExtraHeavy, true).unwrap();
        assert!(frag_by(&mut sim, by), "extra heavy");
        // Jammed by the mission: stops it
        let mut sim = behind_a_door(Toughness::Heavy, true).unwrap();
        sim.locked_doors = true;
        sim.gadgets.jammed.push(0);
        assert!(!frag_by(&mut sim, by), "jammed");
    }
}

// The leaf slides, so the older rule stopped the blast with it
#[test]
fn a_recording_without_the_rule_stops_a_blast_as_it_did() {
    let Some(mut sim) = behind_a_door(Toughness::Heavy, false) else { return };
    let by = sim.occupant(0);
    assert!(!frag_by(&mut sim, by));
}

#[test]
fn an_indestructible_door_hides_no_one_from_a_flash() {
    let Some(mut sim) = behind_a_door(Toughness::Indestructible, true) else { return };
    let head = sim.blast_samples(Actor::Player(0))[0];
    assert!(sim.flash_clear(None, NEAR_SIDE, head));
    assert!(!sim.blast_clear(None, NEAR_SIDE, head));
    let mut ev = Vec::new();
    let by = sim.occupant(0);
    sim.original_flash = true;
    // Turned to face it
    sim.players[0].look.0 = quantize(180.0);
    sim.flashbang(NEAR_SIDE, None, by, None, GrenadeDef::flashbang().class_name(), &mut ev);
    assert!(ev.iter().any(|e| matches!(e, Event::PlayerFlash { seconds, .. } if *seconds > 0.0)));
}

/// The man stands in room 2, the blast in room 1, within reach and with nothing in the way
#[test]
fn a_blast_reaches_only_the_rooms_its_walk_through_the_doorways_finds() {
    if !std::path::Path::new("data/kit/ecm.txt").exists() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    for (portal, hurt) in [(false, false), (true, true)] {
        let mut sim = two_rooms_fixture::sim_with([-500.0, 0.0, -100.0, 500.0, 300.0, 150.0], 0.0, portal);
        sim.blast_rules = true;
        sim.players[0].player.pos = [0.0, 0.0, 0.0];
        let by = sim.occupant(0);
        let mut ev = Vec::new();
        sim.blast([0.0, 100.0, -200.0], by, None, "Grenade", None, None, &mut ev);
        assert_eq!(sim.players[0].hp < PLAYER_HP, hurt, "with a doorway: {portal}, {ev:?}");
    }
}

#[test]
fn a_smoke_grenade_never_blasts() {
    for rules in [true, false] {
        let level = Rc::new(crate::demo::map());
        let world = CollisionWorld::from_map(&level, Params::default());
        let mut sim = Sim::new(level, world, config(), None, Vec::new());
        sim.add_player([0.0, 0.0, 0.0]);
        sim.blast_rules = rules;
        let by = sim.occupant(0);
        sim.thrown.push(Thrown { grenade: Grenade::thrown([0.0, 30.0, 100.0], [0.0, -1.0, 0.0], 0.0, [0.0; 3]).with_fuse(0.0), owner: 0, by, side: None, def: Some(Rc::new(GrenadeDef::smoke())), room: None, flying: Default::default() });
        let ev: Vec<Event> = (0..120).flat_map(|_| sim.tick(&[Input::default()], TICK)).collect();
        assert!(sim.thrown.is_empty(), "it went off");
        assert_eq!(ev.iter().any(|e| matches!(e, Event::Blast { .. })), !rules, "{ev:?}");
    }
}

/// Player 0 posed by the game's model, crouched or not, or none without it
fn posed(crouched: bool) -> Option<Sim> {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let chars = Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc")?;
    chars.rig.as_ref()?;
    let mut sim = Sim::new(level, world, config(), Some(chars), Vec::new());
    sim.add_player([0.0, 0.0, 0.0]);
    sim.blast_rules = true;
    sim.players[0].player.crouched = crouched;
    Some(sim)
}

#[test]
fn a_blast_tries_a_mans_posed_head_and_hips_and_a_point_beside_his_knee() {
    let Some(stand) = posed(false) else {
        eprintln!("SKIPPED: no game data");
        return;
    };
    let [head, hips, side] = stand.blast_samples(Actor::Player(0));
    println!("standing: head {head:?}, hips {hips:?}");
    assert!((140.0..190.0).contains(&head[1]) && (70.0..120.0).contains(&hips[1]), "{head:?} {hips:?}");
    // 30 up, 18 to the body's -x, whatever the posture, turned with the body
    assert!((side[1] - 30.0).abs() < 1e-3 && ((side[0].powi(2) + side[2].powi(2)).sqrt() - 18.0).abs() < 1e-3, "{side:?}");
    let low = posed(true).unwrap();
    let [crouch_head, crouch_hips, crouch_side] = low.blast_samples(Actor::Player(0));
    assert!(crouch_head[1] < head[1] - 20.0 && crouch_hips[1] < hips[1] - 20.0, "{crouch_head:?} {crouch_hips:?}");
    assert_eq!(crouch_side, side);
    let mut turned = posed(false).unwrap();
    turned.players[0].look.0 = quantize(90.0);
    let [_, _, other] = turned.blast_samples(Actor::Player(0));
    assert!(((other[0] - side[0]).powi(2) + (other[2] - side[2]).powi(2)).sqrt() > 20.0, "{side:?} {other:?}");
}

#[test]
fn a_blast_tries_a_characters_posed_head_and_hips_too() {
    let Some(mut sim) = posed(false) else {
        eprintln!("SKIPPED: no game data");
        return;
    };
    sim.npcs.push(crate::sim::characters::Npc { pos: [300.0, 100.0, 0.0], floor: 0.0, scale: [1.0; 3], ..Default::default() });
    let [head, hips, side] = sim.blast_samples(Actor::Npc(0));
    assert!((140.0..190.0).contains(&head[1]) && (70.0..120.0).contains(&hips[1]), "{head:?} {hips:?}");
    assert!((head[0] - 300.0).abs() < 40.0 && (side[0] - 282.0).abs() < 1e-3 && (side[1] - 30.0).abs() < 1e-3, "{head:?} {side:?}");
}

/// A demo room and a man in it
fn man() -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let mut sim = Sim::new(level, world, config(), None, Vec::new());
    sim.add_player([0.0, 0.0, 0.0]);
    sim.blast_rules = true;
    sim
}

fn length(v: V3) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

// The man the player plays and a man the AI plays: the same code
#[test]
fn a_man_throws_from_his_eye_along_his_look_within_the_spread_his_reticle_shows() {
    for ai in [false, true] {
        let mut sim = man();
        sim.players[0].ai_played = ai;
        sim.players[0].aim.angle = 0.1;
        let look = [0.0, 0.0, 1.0];
        let mut most = 0.0f32;
        for _ in 0..50 {
            let g = sim.hand_throw(0, look, 1.0);
            assert_eq!(g.pos, sim.eye(0));
            assert!((length(g.vel) - 1980.0).abs() < 0.1, "{:?}", g.vel);
            let off = (g.vel[2] / length(g.vel)).clamp(-1.0, 1.0).acos();
            assert!(off <= 0.1f32.atan() + 1e-4, "{off}");
            most = most.max(off);
        }
        // Most go out toward the edge
        assert!(most > 0.08, "{most}");
        sim.players[0].player.crouched = true;
        let g = sim.hand_throw(0, look, 1.0);
        assert!((length(g.vel) - 1188.0).abs() < 0.1, "{:?}", g.vel);
    }
}

#[test]
fn a_grenade_in_hand_has_the_grenade_spread_of_the_mans_grenades_skill() {
    for skill in [1.0, 0.2] {
        let mut sim = man();
        sim.players[0].grenades_skill = skill;
        sim.players[0].equipped_grenade = true;
        for _ in 0..120 {
            sim.tick(&[Input::default()], TICK);
        }
        let want = aim::grenade_angle(skill, aim::Pace::Stopped, false, false, false);
        assert!((sim.players[0].aim.angle - want).abs() < 1e-5, "{skill}: {} against {want}", sim.players[0].aim.angle);
    }
}

#[test]
fn a_thrown_frag_leaves_the_hand_at_the_eye_with_no_lift() {
    let mut sim = man();
    sim.players[0].throw_from_eye = false;
    let mut level = Input { grenade: true, ..Input::default() };
    sim.tick(&[level], TICK);
    level.grenade = false;
    level.fire = true;
    for _ in 0..200 {
        sim.tick(&[level], TICK);
    }
    level.fire = false;
    sim.players[0].grenades_skill = 1.0;
    for _ in 0..120 {
        sim.tick(&[level], TICK);
        if !sim.thrown.is_empty() {
            break;
        }
    }
    let g = &sim.thrown[0].grenade;
    let eye = sim.eye(0);
    // One tick flown, from the eye, level but for the spread
    assert!((g.pos[1] - eye[1]).abs() < 3.0 && length([g.pos[0] - eye[0], 0.0, g.pos[2] - eye[2]]) < 40.0, "{:?} {eye:?}", g.pos);
    assert!((g.vel[1] / length(g.vel)).abs() < 0.03, "{:?}", g.vel);
}

/// Seconds from a `def` leaving the hand, thrown up into the open, to its going off or its cloud
fn goes_off_after(sim: &mut Sim, def: GrenadeDef) -> f32 {
    let by = sim.occupant(0);
    let grenade = sim.hand_grenade(0, [0.0, 1.0, 0.0], 0.0, Some(&def));
    sim.thrown.push(Thrown { grenade, owner: 0, by, side: None, def: Some(Rc::new(def)), room: None, flying: Default::default() });
    for tick in 1..600 {
        let events = sim.tick(&[Input::default()], TICK);
        if events.iter().any(|e| matches!(e, Event::Blast { .. } | Event::Flash { .. } | Event::Smoke { .. })) {
            return tick as f32 * TICK;
        }
    }
    panic!("never went off");
}

#[test]
fn a_frag_goes_off_two_seconds_after_the_throw_and_a_flashbang_and_smoke_one() {
    for (def, want, old) in [(GrenadeDef::frag(), 2.0, 4.0), (GrenadeDef::flashbang(), 1.0, 3.0), (GrenadeDef::smoke(), 1.0, 3.0)] {
        for rules in [true, false] {
            let mut sim = man();
            sim.god = true;
            sim.blast_rules = rules;
            sim.smoke_cloud = true;
            let after = goes_off_after(&mut sim, def.clone());
            if rules {
                assert!((after - want).abs() <= TICK * 1.5, "{def:?}: {after}");
            } else if !def.is_smoke() {
                assert!((after - old).abs() <= TICK * 1.5, "{def:?}: {after}");
            } else {
                assert!(after >= old - TICK * 1.5, "{def:?}: {after}");
            }
        }
    }
}

#[test]
fn a_smoke_clouds_sight_follows_its_canister() {
    let mut sim = man();
    sim.smoke_cloud = true;
    let by = sim.occupant(0);
    // A canister about to start its cloud, up in the air
    let grenade = Grenade::thrown([0.0, 250.0, 100.0], [1.0, 0.0, 0.0], 0.0, [0.0; 3]).with_fuse(TICK * 0.5);
    sim.thrown.push(Thrown { grenade, owner: 0, by, side: None, def: Some(Rc::new(GrenadeDef::smoke())), room: None, flying: Default::default() });
    sim.tick(&[Input::default()], TICK);
    let born = sim.smoke[0].pos;
    for _ in 0..30 {
        sim.tick(&[Input::default()], TICK);
    }
    assert!(sim.smoke[0].pos[1] < born[1] - 50.0, "it fell with the canister: {born:?} {:?}", sim.smoke[0].pos);
    assert_eq!(sim.canisters.len(), 1);
}

// Its own thrower and another man alike, past its first tenth of a second
#[test]
fn a_hand_grenade_bounces_off_the_men_in_its_way() {
    for man_at in [0usize, 1] {
        let mut sim = man();
        sim.god = true;
        sim.add_player([0.0, 0.0, 300.0]);
        let feet = sim.players[man_at].player.pos;
        let toward = if man_at == 0 { -1.0 } else { 1.0 };
        let by = sim.occupant(0);
        let from = [feet[0], feet[1] + 100.0, feet[2] - toward * 150.0];
        let grenade = Grenade::by_hand(from, [0.0, 0.0, toward], 0.0, false).with_fuse(grenade::original_fuse_of(None));
        sim.thrown.push(Thrown { grenade, owner: 0, by, side: None, def: None, room: None, flying: Default::default() });
        for _ in 0..24 {
            sim.tick(&[Input::default(), Input::default()], TICK);
        }
        let g = &sim.thrown[0].grenade;
        assert!(g.vel[2] * toward <= 0.0 && (g.pos[2] - feet[2]) * toward < 0.0, "man {man_at}: {g:?}");
    }
}

/// A man at 0,0,0 facing panes of the kinds given, one behind the other from z = 100, in a live game's rules for glass
fn facing_panes(kinds: &[crate::glass::Kind]) -> Sim {
    let mut sim = man();
    let quad = |z: f32| [[-50.0, 50.0, z], [50.0, 50.0, z], [50.0, 150.0, z], [-50.0, 150.0, z]];
    let named: Vec<(String, [V3; 4])> = (0..kinds.len()).map(|i| (format!("pane{i}"), quad(100.0 + 100.0 * i as f32))).collect();
    let listed: Vec<(&str, [V3; 4])> = named.iter().map(|(n, q)| (n.as_str(), *q)).collect();
    sim.world = CollisionWorld::floor_with_panes(0.0, 3000.0, &[], &listed);
    let tri = |p: [V3; 3]| crate::glass::PaneTri { p, uv: [[0.0; 2]; 3] };
    sim.panes = named.iter().zip(kinds).map(|((name, q), &kind)| crate::glass::Pane { name: name.clone(), kind, object: 0, material: 0, opacity: 0.5, tris: vec![tri([q[0], q[1], q[2]]), tri([q[0], q[2], q[3]])] }).collect();
    sim.broken_at = vec![None; kinds.len()];
    sim.pane_hits = vec![0; kinds.len()];
    sim.thrown_collision = true;
    sim.glass_bounce = crate::recording::live_glass_bounce();
    sim
}

/// A frag from z = 0 at `speed` along +z: how far along it gets in a quarter of a second, and the events
fn thrown_at_glass(sim: &mut Sim, speed: f32) -> (f32, Vec<Event>) {
    let by = sim.occupant(0);
    sim.thrown.clear();
    sim.thrown.push(Thrown { grenade: Grenade { pos: [0.0, 100.0, 40.0], vel: [0.0, 0.0, speed], fuse: 2.0, spin: 0.0, at_rest: false }, owner: 0, by, side: None, def: None, room: None, flying: Default::default() });
    let (mut far, mut ev) = (0.0f32, Vec::new());
    for _ in 0..15 {
        ev.extend(sim.tick(&[Input::default()], TICK));
        far = far.max(sim.thrown[0].grenade.pos[2]);
    }
    (far, ev)
}

#[test]
fn in_a_live_game_a_fast_grenade_goes_through_ordinary_glass_and_no_other() {
    use crate::glass::Kind;
    let broke = |ev: &[Event]| ev.iter().any(|e| matches!(e, Event::Glass { .. }));
    let mut sim = facing_panes(&[Kind::Standard]);
    let (far, ev) = thrown_at_glass(&mut sim, 1500.0);
    assert!(broke(&ev) && far > 110.0, "ordinary, fast: {far}");
    let mut sim = facing_panes(&[Kind::Standard]);
    let (far, ev) = thrown_at_glass(&mut sim, 800.0);
    assert!(!broke(&ev) && far < 100.0, "ordinary, slow: {far}");
    for kind in [Kind::Safety, Kind::BulletResistant, Kind::HeavyBulletResistant] {
        let mut sim = facing_panes(&[kind]);
        for k in 1..=10 {
            let (far, ev) = thrown_at_glass(&mut sim, 1500.0);
            assert!(!broke(&ev) && far < 100.0, "{kind:?}: {far}");
            assert_eq!(sim.pane_hits[0], 3 * k, "{kind:?} takes each strike");
        }
        // The count past 30 breaks safety glass, and the grenade that did it comes back off it
        let (far, ev) = thrown_at_glass(&mut sim, 1500.0);
        assert_eq!(broke(&ev), kind == Kind::Safety, "{kind:?}");
        assert!(far < 100.0, "{kind:?}: {far}");
    }
}

/// Every roll does the same: `health` and `stun` at any distance of the grenade's reach
fn certain(health: &str, stun: &str) -> crate::ecm::Ecm {
    let chart = |of: &str, what: &str, damage: &str| format!("BeginChart\n0.0 100000.0 {damage}\nBeginList\n\"{what}\" 1 100\nEndList\nEndChart\n//{of}\n");
    let device = |name: &str, blast: &str| format!("\"{name}\" 0 \"grenade\"\n{blast}\n15.0 15.0\n900.0 900.0\n0.0 0.0\n1.0\n0.0 0.0\nBeginList\nEndList\n5.0 13.0\n0.0 0.0 0.0 0.0\n");
    let text = format!("BeginList\n{}{}EndList\n{}{}", device("Grenade", "15.0 0.0"), device("Flashbang", "1.0 13.0"), chart("stun", stun, ""), chart("kill", health, "10"));
    crate::ecm::parse(&text).unwrap_or_else(|e| panic!("{e:?} in {text}"))
}

/// A frag half a metre up, 2 m in front of the man, by a terrorist
fn frag_near(sim: &mut Sim) -> Vec<Event> {
    let mut ev = Vec::new();
    sim.blast([0.0, 100.0, -200.0], TERRORIST, None, "Grenade", None, None, &mut ev);
    ev
}

#[test]
fn each_wound_of_a_blast_counts_for_a_player_as_for_any_man() {
    for ai in [false, true] {
        let mut sim = man();
        sim.players[0].ai_played = ai;
        sim.ecm = certain("wounded", "no effect");
        frag_near(&mut sim);
        assert_eq!((sim.players[0].wounds, sim.players[0].leg_wounds), (3, 0), "ai {ai}");
        assert!((sim.players[0].hp - (PLAYER_HP - 3.0 * sim.player_wound(0))).abs() < 1e-3, "{}", sim.players[0].hp);
        // Under god mode nothing counts
        let mut sim = man();
        sim.god = true;
        sim.ecm = certain("wounded", "no effect");
        frag_near(&mut sim);
        assert_eq!((sim.players[0].wounds, sim.players[0].hp), (0, PLAYER_HP));
    }
}

#[test]
fn a_blast_that_kills_a_player_is_heard_as_a_death_and_stuns_him_no_more() {
    use crate::voice::HitState;
    for (health, want) in [("dead", HitState::Dead), ("incapacitated", HitState::Incapacitated)] {
        let mut sim = man();
        sim.ecm = certain(health, "dazed");
        let rng = sim.rng;
        frag_near(&mut sim);
        assert!(sim.players[0].respawn_at.is_some());
        assert_eq!(sim.hits_taken, vec![(0, want)]);
        assert_ne!(sim.rng, rng);
    }
}

#[test]
fn a_blast_stuns_the_men_it_leaves_standing_for_its_short_time() {
    for ai in [false, true] {
        for (stun, seconds) in [("stunned", 0.2), ("dazed", 0.6)] {
            let mut sim = man();
            sim.players[0].ai_played = ai;
            sim.ecm = certain("no effect", stun);
            frag_near(&mut sim);
            assert!((sim.players[0].stunned_until - sim.time - seconds).abs() < 1e-4, "ai {ai} {stun}: {}", sim.players[0].stunned_until);
        }
    }
}

/// The human player, the man a watcher follows (the AI plays the player's own slot) and a teammate
#[test]
fn a_strong_flash_stuns_every_operative_whoever_plays_him() {
    if !std::path::Path::new("data/kit/ecm.txt").exists() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    for (own, ai) in [(true, false), (true, true), (false, true)] {
        let mut sim = man();
        sim.original_flash = true;
        (sim.players[0].own, sim.players[0].ai_played) = (own, ai);
        // Turned to face it
        sim.players[0].look.0 = quantize(180.0);
        let mut ev = Vec::new();
        let eye = sim.eye(0);
        sim.flashbang([0.0, eye[1], -300.0], None, TERRORIST, None, "Flashbang", &mut ev);
        assert!((sim.players[0].stunned_until - sim.time - 1.0).abs() < 1e-4, "own {own} ai {ai}: {} {ev:?}", sim.players[0].stunned_until);
    }
}

#[test]
fn without_the_rule_a_blast_neither_stuns_nor_counts_wounds() {
    let mut sim = man();
    sim.blast_rules = false;
    sim.ecm = certain("wounded", "dazed");
    frag_near(&mut sim);
    assert!(sim.players[0].hp < PLAYER_HP);
    assert_eq!((sim.players[0].wounds, sim.players[0].stunned_until), (0, 0.0));
}

/// A hostage in a body of his own, on that body's skeleton
#[test]
fn a_blast_finds_a_mans_head_and_hips_in_his_own_bodys_skeleton() {
    let Some(mut sim) = posed(false) else {
        eprintln!("SKIPPED: no game data");
        return;
    };
    let chars = sim.characters.as_mut().unwrap();
    let body = chars.add_body(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), None).unwrap();
    sim.npcs.push(crate::sim::characters::Npc { pos: [300.0, 100.0, 0.0], floor: 0.0, scale: [1.0; 3], body: Some(body), ..Default::default() });
    let want = sim.blast_samples(Actor::Npc(0));
    // The team's skeleton counts its bones the other way round
    let team = sim.characters.as_mut().unwrap().rig.as_mut().unwrap();
    let names: Vec<String> = team.skeleton.bones.iter().rev().map(|b| b.name.clone()).collect();
    for (b, name) in team.skeleton.bones.iter_mut().zip(names) {
        b.name = name;
    }
    assert_eq!(sim.blast_samples(Actor::Npc(0)), want);
    assert!((want[0][0] - 300.0).abs() < 40.0 && want[0][1] > 140.0, "{want:?}");
}

/// Room 2 with a wall of its own at z = 100, which nobody stands in: its walls are out of the player's world
fn far_room() -> Sim {
    let mut sim = two_rooms_fixture::linked();
    sim.blast_rules = true;
    sim.smoke_cloud = true;
    two_rooms_fixture::put_up_the_wall(&mut sim);
    sim.set_applied_rooms(Some(vec![SolidRoom::whole(1)]));
    sim
}

#[test]
fn a_wall_of_a_room_no_player_is_in_stops_a_blast_and_a_flash() {
    let sim = far_room();
    let (from, behind) = ([0.0, 100.0, 0.0], [0.0, 100.0, 130.0]);
    assert!(!sim.blast_clear(None, from, behind), "a blast went through it");
    assert!(!sim.flash_clear(None, from, behind), "a flash went through it");
    assert!(sim.blast_clear(None, from, [0.0, 100.0, 90.0]) && sim.flash_clear(None, from, [0.0, 100.0, 90.0]));
}

#[test]
fn a_canister_lies_on_the_floor_of_a_room_no_player_is_in() {
    let mut sim = two_rooms_fixture::sim_with([-500.0, 50.0, -100.0, 500.0, 300.0, 150.0], 60.0, false);
    sim.blast_rules = true;
    sim.smoke_cloud = true;
    sim.thrown_collision = true;
    let by = sim.occupant(0);
    let grenade = Grenade::thrown([0.0, 150.0, 50.0], [0.0, -1.0, 0.0], 0.0, [0.0; 3]).with_fuse(TICK * 0.5);
    sim.thrown.push(Thrown { grenade, owner: 0, by, side: None, def: Some(Rc::new(GrenadeDef::smoke())), room: None, flying: Default::default() });
    for _ in 0..240 {
        sim.tick(&[Input::default()], TICK);
    }
    let at = sim.canisters[0].grenade.pos;
    assert!((60.0..80.0).contains(&at[1]), "{at:?}");
}

#[test]
fn what_is_solid_after_a_grenades_flight_is_what_is_solid_to_the_players_again() {
    let mut sim = two_rooms_fixture::linked();
    sim.blast_rules = true;
    let by = sim.occupant(0);
    sim.thrown.push(Thrown { grenade: Grenade::thrown([0.0, 150.0, 50.0], [0.0, -1.0, 0.0], 0.0, [0.0; 3]).with_fuse(2.0), owner: 0, by, side: None, def: None, room: None, flying: Default::default() });
    let mut ev = Vec::new();
    sim.update_grenades(TICK, &mut ev);
    let after = sim.applied_rooms.clone();
    sim.apply_union_rooms();
    assert_eq!(after, sim.applied_rooms);
}

#[test]
fn a_flash_walks_from_the_grenades_own_room() {
    if !std::path::Path::new("data/kit/ecm.txt").exists() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    // The man and the flash are in room 2's volume; the grenade never left room 1, which no doorway joins to it
    for (room, flashed) in [(None, true), (Some(1), false)] {
        let mut sim = two_rooms_fixture::wall_of_a_room_nobody_is_in();
        (sim.blast_rules, sim.original_flash) = (true, true);
        sim.players[0].player.pos = [0.0, 0.0, 100.0];
        sim.players[0].look.0 = quantize(180.0);
        let mut ev = Vec::new();
        sim.flashbang([0.0, 160.0, -50.0], room, TERRORIST, None, "Flashbang", &mut ev);
        assert_eq!(ev.iter().any(|e| matches!(e, Event::PlayerFlash { .. })), flashed, "room {room:?}: {ev:?}");
    }
}

#[test]
fn a_blast_breaks_glass_and_doors_only_in_the_rooms_its_walk_finds() {
    for portal in [false, true] {
        let mut sim = two_rooms_fixture::sim_with([-500.0, 0.0, -100.0, 500.0, 300.0, 150.0], 0.0, portal);
        sim.blast_rules = true;
        sim.pane_blasts = true;
        sim.ecm = certain("no effect", "no effect");
        sim.players[0].player.pos = [-400.0, 0.0, -400.0];
        let tri = |p: [V3; 3]| crate::glass::PaneTri { p, uv: [[0.0; 2]; 3] };
        let q: [V3; 4] = [[-50.0, 50.0, 0.0], [50.0, 50.0, 0.0], [50.0, 150.0, 0.0], [-50.0, 150.0, 0.0]];
        sim.panes = vec![crate::glass::Pane { name: "2_glass".to_string(), kind: crate::glass::Kind::Standard, object: 0, material: 0, opacity: 0.5, tris: vec![tri([q[0], q[1], q[2]]), tri([q[0], q[2], q[3]])] }];
        sim.broken_at = vec![None];
        sim.pane_hits = vec![0];
        frag_near(&mut sim);
        assert_eq!(sim.broken_at[0].is_some(), portal, "with a doorway: {portal}");
    }
}

#[test]
fn a_flashbangs_blast_keeps_to_its_own_radius_whatever_the_flash_rule() {
    let mut sim = man();
    sim.ecm = certain("wounded", "dazed");
    let mut ev = Vec::new();
    // 5 m off: within its flash, past its blast
    let stunned = sim.explosion_damage([0.0, 100.0, -500.0], None, TERRORIST, None, "Flashbang", None, &mut ev);
    assert!(stunned.is_empty() && sim.players[0].hp == PLAYER_HP, "{stunned:?} {ev:?}");
}

/// A flash as far from his eye as the dazed range's 5 m, a little nearer and a little further by his head
#[test]
fn a_flashs_distance_to_a_player_is_to_his_head() {
    let Some(mut sim) = posed(false) else {
        eprintln!("SKIPPED: no game data");
        return;
    };
    sim.original_flash = true;
    // Facing along -z, and the flash straight ahead of his eye
    sim.players[0].look.0 = quantize(180.0);
    let (head, eye) = (sim.blast_samples(Actor::Player(0))[0], sim.eye(0));
    let to = |p: V3, off: f32| dist3(p, [eye[0], eye[1], eye[2] - off]);
    let apart = to(head, 500.0) - 500.0;
    assert!(apart.abs() > 0.5, "{head:?} {eye:?}");
    for (off, stunned) in [(500.0 - apart * 0.5, apart < 0.0), (500.0 - apart * 1.5, true), (500.0 + apart.abs() * 2.0, false)] {
        sim.players[0].stunned_until = 0.0;
        sim.flashbang([eye[0], eye[1], eye[2] - off], None, TERRORIST, None, "Flashbang", &mut Vec::new());
        assert_eq!(sim.players[0].stunned_until > sim.time, to(head, off) <= 500.0, "{off} from the eye, {} from the head, {stunned}", to(head, off));
    }
}

/// Two grenades rolling, and a door that swings into one: each keeps its own state, and nothing is left behind
#[test]
fn a_grenade_pushed_while_it_rolls_goes_on_rolling() {
    let mut sim = man();
    let by = sim.occupant(0);
    let at = |x: f32| Thrown { grenade: Grenade { pos: [x, 20.0, 200.0], vel: [0.0, 0.0, 300.0], fuse: 2.0, spin: 0.0, at_rest: false }, owner: 0, by, side: None, def: None, room: None, flying: Flying { rolling: true, ..Default::default() } };
    sim.thrown = vec![at(0.0), at(300.0)];
    // One moved by something between two ticks
    sim.thrown[0].grenade.pos[1] += 10.0;
    let before: Vec<f32> = sim.thrown.iter().map(|t| t.grenade.vel[1]).collect();
    sim.tick(&[Input::default()], TICK);
    // The first step of a roll has no gravity; the next, with nothing struck, has it again
    let half: f32 = 980.0 * (TICK - 1.0 / 120.0);
    for (t, was) in sim.thrown.iter().zip(before) {
        assert!((t.grenade.vel[1] - was + half).abs() < 1.0, "{:?}", t.grenade.vel);
        assert!(!t.flying.rolling);
    }
}

/// A square throw through a pane is no faster behind it, and a graze keeps the share of its angle
#[test]
fn a_grenade_leaves_a_broken_pane_slower_by_the_angle_it_struck_it_at_and_never_faster() {
    let speed = 1500.0;
    for (way, square) in [([0.0, 0.0, 1.0], true), (unit3([1.0, 0.0, 0.02]), false)] {
        let mut sim = facing_panes(&[crate::glass::Kind::Standard; 40]);
        for gi in 0..40 {
            let incoming = way.map(|v| v * speed);
            let mut g = Grenade { pos: [0.0, 100.0, 95.0], vel: incoming, fuse: 2.0, spin: 0.0, at_rest: false };
            let b = grenade::Bounce { point: [0.0, 100.0, 100.0], normal: [0.0, 0.0, -1.0], material: None, speed: -incoming[2], incoming, pane: Some(gi), off_pane: None, level: false, rolled: false };
            sim.through_pane(&mut g, gi, &b, None, &mut Vec::new());
            let share = length(g.vel) / speed;
            let angle = (-g.vel[2] / length(g.vel)).clamp(-1.0, 1.0).acos();
            let want = (angle * 0.392773).min(1.0);
            assert!((share - want).abs() < 1e-3 && share <= 1.0 + 1e-6, "{share} at {angle}");
            // The random turn is up to 0.48 radians, 0.19 of the speed
            assert!(if square { share > 0.99 } else { (share - 0.617).abs() < 0.2 }, "{share}");
        }
    }
}

/// In another room than the man's, where a flash hidden from him does nothing
#[test]
fn a_flash_in_the_next_room_is_hidden_by_a_wall_and_by_no_indestructible_door() {
    if !std::path::Path::new("data/kit/ecm.txt").exists() {
        eprintln!("SKIPPED: no game data");
        return;
    }
    for (door, wall, flashed) in [(true, false, true), (false, true, false), (true, true, true)] {
        let mut sim = two_rooms_fixture::linked();
        (sim.blast_rules, sim.original_flash) = (true, true);
        let leaf = if door { ([-200.0, 0.0, -90.0], [200.0, 300.0, -80.0]) } else { ([900.0, 0.0, 900.0], [901.0, 1.0, 901.0]) };
        sim.world = CollisionWorld::floor_with_door(0.0, 3000.0, &[], leaf);
        if wall {
            sim.world.add_wall(-40.0, 300.0, 500.0);
        }
        sim.door_breaking = vec![crate::door::Breaking { toughness: crate::door::Toughness::Indestructible, ..Default::default() }];
        sim.players[0].player.pos = [0.0, 0.0, 60.0];
        sim.players[0].look.0 = quantize(180.0);
        let mut ev = Vec::new();
        sim.flashbang([0.0, 160.0, -250.0], None, TERRORIST, None, "Flashbang", &mut ev);
        assert_eq!(ev.iter().any(|e| matches!(e, Event::PlayerFlash { whiteout, .. } if *whiteout > 0.0)), flashed, "door {door} wall {wall}: {ev:?}");
    }
}

/// With the model to pose, a man and a character are met on their bodies: at the chest, and not over the head or beside it
#[test]
fn a_hand_grenade_meets_the_posed_body_of_a_man_and_of_a_character() {
    let Some(mut sim) = posed(false) else {
        eprintln!("SKIPPED: no game data");
        return;
    };
    sim.npcs.push(crate::sim::characters::Npc { pos: [300.0, 100.0, 0.0], floor: 0.0, scale: [1.0; 3], ..Default::default() });
    for (who, x) in [(Actor::Player(0), 0.0), (Actor::Npc(0), 300.0)] {
        let [head, hips, _] = sim.blast_samples(who);
        let struck = |at: V3| sim.man_in_the_way([at[0], at[1], at[2] + 100.0], [0.0, 0.0, -1.0], 200.0, None);
        // An upright cylinder in his place would have level normals
        let (dist, normal) = struck(hips).expect("his body");
        assert!((40.0..100.0).contains(&dist) && normal[2] > 0.0 && normal[1].abs() > 1e-3, "{who:?}: {dist} {normal:?}");
        assert!(struck(head).is_some(), "{who:?}");
        assert!(struck([head[0], head[1] + 40.0, head[2]]).is_none() && struck([x + 80.0, head[1], head[2]]).is_none(), "{who:?}");
    }
}

#[test]
fn a_hand_grenade_passes_the_men_in_its_way_for_its_first_tenth_of_a_second() {
    for (age, passes) in [(0.0, true), (0.2, false)] {
        let mut sim = man();
        sim.god = true;
        let by = sim.occupant(0);
        // In front of him, flying at him from half a metre off
        let grenade = Grenade::by_hand([0.0, 100.0, 55.0], [0.0, 0.0, -1.0], 1.0, false).with_fuse(grenade::original_fuse_of(None));
        sim.thrown.push(Thrown { grenade, owner: 0, by, side: None, def: None, room: None, flying: Flying { age, ..Default::default() } });
        for _ in 0..5 {
            sim.tick(&[Input::default()], TICK);
        }
        assert_eq!(sim.thrown[0].grenade.pos[2] < -50.0, passes, "{age}: {:?}", sim.thrown[0].grenade);
    }
}

/// A grenade let down gently on a box that is an object of the map, and on one that is the level itself
#[test]
fn a_grenade_comes_to_rest_on_the_level_and_on_no_object_of_the_map() {
    for object in [false, true] {
        let mut sim = man();
        sim.world = CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([200.0, 0.0, 200.0], [400.0, 50.0, 400.0])]);
        if object {
            sim.world.boxes_are_objects();
        }
        let by = sim.occupant(0);
        sim.thrown.push(Thrown { grenade: Grenade { pos: [300.0, 56.0, 300.0], vel: [0.0, -5.0, 0.0], fuse: 5.0, spin: 0.0, at_rest: false }, owner: 0, by, side: None, def: Some(Rc::new(GrenadeDef::frag())), room: None, flying: Default::default() });
        for _ in 0..60 {
            sim.tick(&[Input::default()], TICK);
        }
        assert_eq!(sim.thrown[0].grenade.at_rest, !object, "{:?}", sim.thrown[0].grenade);
    }
}

/// The bounces a grenade sounds by: the level's face it struck last, for what is no face of the level too
#[test]
fn a_grenade_off_an_object_sounds_as_the_levels_face_it_struck_last() {
    let mut sim = man();
    let hit = |level, material, rolled| grenade::Bounce { point: [0.0; 3], normal: [0.0, 1.0, 0.0], material, speed: 300.0, incoming: [0.0, -300.0, 0.0], pane: None, off_pane: None, level, rolled };
    let mut flying = Flying::default();
    let mut heard = |b: grenade::Bounce| {
        let mut ev = Vec::new();
        sim.bounced(&b, &mut flying, None, &mut ev);
        ev.len()
    };
    assert_eq!(heard(hit(false, None, false)), 0, "nothing of the level struck yet");
    assert_eq!(heard(hit(true, Some(0), false)), 1);
    assert_eq!(heard(hit(false, None, false)), 1, "a man, after the floor");
    assert_eq!(heard(hit(true, Some(0), true)), 0, "rolling");
    assert_eq!(heard(hit(true, None, false)), 0, "a face with no material");
    assert_eq!(heard(hit(false, None, false)), 0, "and a man after it");
}

/// What the setting that has shut doors stop blasts does for a player's man, an AI's man, a terrorist's place and a flash
#[test]
fn with_the_setting_a_shut_door_that_stands_keeps_a_blast_from_the_men_behind_it() {
    // The door is shut, a little open, or gone
    for (setting, open, gone, hurt) in [(false, 0.0, false, true), (true, 0.0, false, false), (true, 0.3, false, true), (true, 0.0, true, true)] {
        for (by_player, ai) in [(true, false), (false, false), (false, true)] {
            let Some(mut sim) = behind_a_door(Toughness::Heavy, true) else { return };
            sim.doors_stop_blasts = setting;
            sim.players[0].ai_played = ai;
            sim.door_states = vec![crate::door::DoorState { open, gone, ..Default::default() }];
            sim.npcs.push(crate::sim::characters::Npc { pos: [0.0, 100.0, 80.0], floor: 0.0, scale: [1.0; 3], ..Default::default() });
            let by = if by_player { sim.occupant(0) } else { TERRORIST };
            let was = sim.npcs[0].health.hp;
            assert_eq!(frag_by(&mut sim, by), hurt, "setting {setting}, {open} open, gone {gone}, by a player {by_player}, ai {ai}");
            assert_eq!(sim.npcs[0].health.hp < was || sim.npcs[0].health.wounds > 0 || sim.npcs[0].health.is_dead(), hurt, "the character: setting {setting}, {open} open, gone {gone}");
        }
    }
}

#[test]
fn with_the_setting_a_flash_does_nothing_through_a_shut_door() {
    for (setting, open, flashed) in [(false, 0.0, true), (true, 0.0, false), (true, 0.3, true)] {
        for ai in [false, true] {
            let Some(mut sim) = behind_a_door(Toughness::Heavy, true) else { return };
            sim.original_flash = true;
            sim.doors_stop_blasts = setting;
            sim.players[0].ai_played = ai;
            sim.players[0].own = !ai;
            sim.players[0].look.0 = quantize(180.0);
            sim.door_states = vec![crate::door::DoorState { open, ..Default::default() }];
            let (mut ev, by) = (Vec::new(), TERRORIST);
            sim.flashbang([0.0, 160.0, -60.0], None, by, None, "Flashbang", &mut ev);
            assert_eq!(sim.players[0].stunned_until > 0.0, flashed, "setting {setting}, {open} open, ai {ai}: {ev:?}");
        }
    }
}

/// A charge on the door blows it away, and does not spare who stands behind it for that door; another charge's door does
#[test]
fn with_the_setting_the_door_a_charge_is_on_keeps_no_one_from_it() {
    use crate::equipment::ChargeKind;
    use crate::gadget::Placed;
    for (door, hurt) in [(Some(0), true), (None, false)] {
        let Some(mut sim) = behind_a_door(Toughness::Heavy, true) else { return };
        (sim.doors_stop_blasts, sim.door_destroyed) = (true, true);
        sim.door_states = vec![Default::default()];
        let charge = Placed { kind: ChargeKind::Breaching, pos: [0.0, 100.0, -5.0], facing: [0.0, 0.0, 1.0], normal: [0.0, 0.0, -1.0], door, by: 0, record: "Grenade".into(), model: None, leaf: None, id: 0, set_at: 0.0 };
        sim.gadgets.placed.push(charge);
        sim.set_off(0, &mut Vec::new());
        assert_eq!(sim.players[0].hp < PLAYER_HP, hurt, "on door {door:?}");
        assert!(sim.charge_door.is_none());
    }
}

/// `certain`'s frag as a directional one that harms only within its front zone, 2 m wide and high, and behind it only what is
/// in the back zone, to 1 m
fn facing_ecm(health: &str) -> crate::ecm::Ecm {
    let mut ecm = certain(health, "no effect");
    let class = &mut ecm.explosions[0];
    let none = crate::ecm::Zone { kill_range: 0.0, stun_range: 0.0, blast_kill: 0.0, ..class.zone.clone() };
    let frame = [2.0, 2.0, 2.0, 2.0, 10.0, 2.0, 2.0, 2.0, 2.0, 10.0];
    class.back = Some(crate::ecm::Directional { back_blast_radius: 1.0, back_flash_radius: 0.0, frame, secondary: none.clone(), back: class.zone.clone(), secondary_back: none });
    ecm
}

/// A claymore's or a breaching charge's blast takes each part of a man by the zone it is in, whoever plays him, as it does a door
#[test]
fn a_directional_blast_harms_only_the_men_in_its_zones() {
    // Two metres in front of the man, who stands at the origin; without the rule it is round
    for (rules, axis, hurt) in [
        (true, [0.0, 0.0, 1.0], true), (true, [0.0, 0.0, -1.0], false), (true, [1.0, 0.0, 0.0], false),
        (false, [0.0, 0.0, 1.0], true), (false, [0.0, 0.0, -1.0], true), (false, [1.0, 0.0, 0.0], true),
    ] {
        for ai in [false, true] {
            let mut sim = man();
            sim.blast_rules = rules;
            sim.players[0].ai_played = ai;
            sim.ecm = facing_ecm("dead");
            sim.npcs.push(crate::sim::characters::Npc { pos: [0.0, 100.0, 0.0], floor: 0.0, scale: [1.0; 3], ..Default::default() });
            sim.blast([0.0, 100.0, -200.0], TERRORIST, None, "Grenade", Some(axis), None, &mut Vec::new());
            assert_eq!(sim.players[0].respawn_at.is_some(), hurt, "rules {rules}, ai {ai}, facing {axis:?}");
            assert_eq!(sim.npcs[0].health.is_dead(), hurt, "the character: rules {rules}, facing {axis:?}");
        }
    }
}

/// `certain`'s frag 60 units before a pane of ordinary glass, with a man far off
fn by_a_pane() -> Sim {
    let mut sim = facing_panes(&[crate::glass::Kind::Standard]);
    sim.players[0].player.pos = [0.0, 0.0, -900.0];
    sim.pane_blasts = true;
    sim.ecm = facing_ecm("no effect");
    sim
}

#[test]
fn a_directional_blast_breaks_the_glass_in_its_zones_only() {
    for (axis, broken) in [([0.0, 0.0, 1.0], true), ([1.0, 0.0, 0.0], false)] {
        let mut sim = by_a_pane();
        sim.blast([0.0, 100.0, -100.0], TERRORIST, None, "Grenade", Some(axis), None, &mut Vec::new());
        assert_eq!(sim.broken_at[0].is_some(), broken, "facing {axis:?}");
    }
}

#[test]
fn a_flashbangs_blast_breaks_the_glass_within_its_blast_radius() {
    for (rules, z, broken) in [(true, 40.0, true), (true, -20.0, false), (false, 40.0, false)] {
        let mut sim = by_a_pane();
        (sim.blast_rules, sim.original_flash) = (rules, true);
        let mut ev = Vec::new();
        sim.flashbang([0.0, 100.0, z], None, TERRORIST, None, "Flashbang", &mut ev);
        assert_eq!(sim.broken_at[0].is_some(), broken, "rules {rules}, at {z}");
        assert_eq!(ev.iter().filter(|e| matches!(e, Event::Glass { .. })).count(), usize::from(broken), "{ev:?}");
    }
}

#[test]
fn a_door_a_flashbang_destroys_still_hides_the_men_behind_it_from_that_flash() {
    for ai in [false, true] {
        let Some(mut sim) = behind_a_door(Toughness::Heavy, true) else { return };
        (sim.original_flash, sim.doors_stop_blasts, sim.door_destroyed) = (true, true, true);
        sim.players[0].ai_played = ai;
        sim.players[0].own = !ai;
        sim.players[0].look.0 = quantize(180.0);
        // Its next hit destroys it
        sim.door_states = vec![crate::door::DoorState { points: Some((1, 60)), ..Default::default() }];
        let mut ev = Vec::new();
        sim.flashbang([0.0, 160.0, -60.0], None, TERRORIST, None, "Flashbang", &mut ev);
        assert!(sim.door_gone(0), "ai {ai}: {ev:?}");
        assert_eq!(sim.players[0].stunned_until, 0.0, "ai {ai}: {ev:?}");
        assert!(!ev.iter().any(|e| matches!(e, Event::PlayerFlash { .. })), "ai {ai}: {ev:?}");
    }
}

/// A leaf that swings over a smoke grenade's canister pushes it on as it does a grenade, and the cloud goes with it; the
/// cloud of another that started in the same moment stays
#[test]
fn a_moving_leaf_pushes_a_canister_and_its_cloud() {
    let leaf = ([-2.0, 0.0, 0.0], [2.0, 200.0, 100.0]);
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::floor_with_moving_door(0.0, 2000.0, &[], leaf, crate::door::Motion::Swing { angle: std::f32::consts::FRAC_PI_2 });
    let mut sim = Sim::new(level, world, config(), None, Vec::new());
    sim.add_player([0.0, 0.0, -1500.0]);
    (sim.thrown_collision, sim.blast_rules, sim.smoke_cloud) = (true, true, true);
    let by = sim.occupant(0);
    let at = [[40.0, grenade::RADIUS, 50.0], [-500.0, grenade::RADIUS, 0.0]];
    for pos in at {
        let grenade = Grenade { pos, vel: [0.0; 3], fuse: TICK * 0.5, spin: 0.0, at_rest: true };
        sim.thrown.push(Thrown { grenade, owner: 0, by, side: None, def: Some(Rc::new(GrenadeDef::smoke())), room: None, flying: Default::default() });
    }
    sim.tick(&[Input::default()], TICK);
    assert_eq!((sim.canisters.len(), sim.smoke.len()), (2, 2));
    sim.door_states[0].head(true);
    for _ in 0..90 {
        sim.tick(&[Input::default()], TICK);
    }
    let c = sim.canisters[0].grenade.pos;
    assert!(dist3(c, at[0]) > 20.0, "the leaf went through it: {c:?}");
    for (k, canister) in sim.canisters.iter().enumerate() {
        let p = canister.grenade.pos;
        assert_eq!(sim.smoke[k].pos, [p[0], p[1] + grenade::SMOKE_LIFT, p[2]], "cloud {k}");
    }
    assert_eq!(sim.canisters[1].grenade.pos, at[1]);
}

/// Each of these surfaces has a bounce sound of its own
#[test]
fn a_grenade_bounces_with_the_sound_of_the_material_it_strikes() {
    let mut sim = man();
    let codes = ["MUD", "SNW", "ICE", "THN", "MET", "WOD", "ASP", "DRY"];
    sim.surfaces = codes.iter().map(|c| crate::stp::material(c)).collect();
    let mut heard = |material: usize| {
        let mut flying = Flying { id: 4, ..Flying::default() };
        let b = grenade::Bounce { point: [0.0; 3], normal: [0.0, 1.0, 0.0], incoming: [0.0, -300.0, 0.0], speed: 300.0, material: Some(material), level: true, pane: None, off_pane: None, rolled: false };
        let mut ev = Vec::new();
        sim.bounced(&b, &mut flying, None, &mut ev);
        ev.into_iter().find_map(|e| match e { Event::Bounce { flight: 4, name, .. } => Some(name), _ => None })
    };
    let names: Vec<Option<String>> = (0..codes.len()).map(&mut heard).collect();
    let want = [Some("C_GRPUD.WAV"), Some("C_BHSNW.WAV"), Some("C_GREAR.WAV"), Some("C_GRMET.WAV"), Some("C_GRMET.WAV"), Some("C_GRWOD.WAV"), Some("C_GRCON.WAV"), Some("C_GREAR.WAV")];
    assert_eq!(names.iter().map(|n| n.as_deref()).collect::<Vec<_>>(), want);
}

#[test]
fn a_blasts_and_a_thrown_things_strikes_are_told_to_the_view_as_what_they_are() {
    use crate::glass::{Kind, Strike};
    // A frag flung at safety glass: it holds, cracked
    let mut sim = facing_panes(&[Kind::Safety]);
    let (_, ev) = thrown_at_glass(&mut sim, 1500.0);
    assert!(ev.iter().any(|e| matches!(e, Event::Crack { pane: 0, by: Strike::Thrown, .. })), "{ev:?}");
    let mut sim = facing_panes(&[Kind::Standard]);
    let (_, ev) = thrown_at_glass(&mut sim, 1500.0);
    assert!(ev.iter().any(|e| matches!(e, Event::Glass { by: Strike::Thrown, .. })), "{ev:?}");
    // A blast's break carries its own point
    let mut sim = by_a_pane();
    let from = [0.0, 100.0, -100.0];
    let mut ev = Vec::new();
    sim.blast(from, TERRORIST, None, "Grenade", None, None, &mut ev);
    assert!(ev.iter().any(|e| matches!(e, Event::Glass { by: Strike::Blast, at, .. } if *at == from)), "{ev:?}");
}
