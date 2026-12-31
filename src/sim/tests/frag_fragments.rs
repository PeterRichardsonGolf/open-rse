//! Hand frags under modern handling (`Sim::frag_fragments`): dead up to 3 m, fragments to 5 m, hurt only where a
//! line to the middle of the body or to the eyes is clear. Ours.

use std::rc::Rc;

use super::*;
use super::frag_doors_tests::made_with;
use crate::combat::BodyPart;
use crate::gfcm::{Armor, BodyArmor};
use crate::sim::frag::{FragBurst, FragLine, fragments_at};

const BY: Occupant = Occupant { slot: usize::MAX, joined: 0 };

/// The middle of the body and the eyes of a man standing at the origin, without a model to pose him
const MIDDLE: f32 = 100.0;
const EYES: f32 = 165.0;

/// The rules of the fragments, on a sim with a man in it
fn rules_on(sim: &mut Sim) {
    sim.gunfire = crate::gfcm::read(std::path::Path::new("data/kit/gfcm.txt")).ok();
    sim.armour_damage = true;
    sim.respawn = false;
    (sim.modern_handling, sim.real_frags, sim.frag_fragments) = (true, true, true);
}

/// The man at the middle of an open floor with `walls` on it; none without the game data
fn open(walls: &[(V3, V3)]) -> Option<Sim> {
    if !["data/kit/ecm.txt", "data/kit/gfcm.txt", "data/kit/sw_9mm.wpn"].iter().all(|f| std::path::Path::new(f).exists()) {
        eprintln!("SKIPPED: no game data");
        return None;
    }
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::floor_with_boxes(0.0, 6000.0, walls);
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.ecm = crate::ecm::read(std::path::Path::new("data/kit/ecm.txt")).unwrap();
    sim.add_player([0.0, 0.0, 0.0]);
    sim.blast_rules = true;
    rules_on(&mut sim);
    Some(sim)
}

/// Where a frag lies `meters` from the middle of the man's body, level with it
fn at(meters: f32) -> V3 {
    [0.0, MIDDLE, meters * 100.0]
}

fn heal(sim: &mut Sim, armor: Armor) {
    let p = &mut sim.players[0];
    (p.hp, p.wounds, p.leg_wounds, p.stun_wounds, p.respawn_at) = (PLAYER_HP, 0, 0, 0, None);
    (p.dazed_until, p.stunned_until) = (0.0, 0.0);
    p.armor = BodyArmor { chest: armor, abdomen: armor, legs: armor, head: armor };
}

/// One hand frag at `c` on the healed man: whether he is dead, whether he is hurt, whether stunned
fn blast(sim: &mut Sim, c: V3, armor: Armor) -> [bool; 3] {
    heal(sim, armor);
    sim.frag_blast = true;
    let stunned = sim.explosion_damage(c, None, BY, None, "Grenade", None, &mut Vec::new());
    let p = &sim.players[0];
    let dead = p.respawn_at.is_some() || p.hp <= 0.0;
    [dead, dead || p.hp < PLAYER_HP, !stunned.is_empty()]
}

/// Of `n` blasts, how many killed, hurt and stunned him
fn count(sim: &mut Sim, c: V3, armor: Armor, n: usize) -> [usize; 3] {
    let mut out = [0; 3];
    for _ in 0..n {
        let got = blast(sim, c, armor);
        for k in 0..3 {
            out[k] += usize::from(got[k]);
        }
    }
    out
}

fn burst(sim: &mut Sim, c: V3, who: Actor) -> Option<FragBurst> {
    let class = sim.ecm.explosion("Grenade").unwrap().clone();
    sim.frag_burst(&class, "Grenade", c, None, who)
}

#[test]
fn the_fragments_and_their_strength_by_the_distance() {
    assert_eq!(fragments_at(2.0, false), Some((true, 0, 1.0)));
    assert_eq!(fragments_at(3.0, false), Some((true, 0, 1.0)));
    for (meters, count) in [(3.01, 4), (3.4, 4), (3.9, 3), (4.4, 2), (4.9, 1)] {
        let (kills, n, share) = fragments_at(meters, false).unwrap();
        assert_eq!((kills, n), (false, count), "{meters} m");
        assert!((share - (5.0 - meters) / 2.0).abs() < 1e-5, "{meters} m: {share}");
    }
    assert_eq!(fragments_at(5.0, false), None);
    assert_eq!(fragments_at(8.2, false), None);
    // Through a shut wooden door: nobody dies of it for sure, and the strength is halved
    assert_eq!(fragments_at(2.0, true), Some((false, 2, 0.5)));
    assert_eq!(fragments_at(4.0, true), Some((false, 1, 0.25)));
    assert_eq!(fragments_at(5.0, true), None);
}

#[test]
fn a_man_8_2_m_down_a_hallway_is_unhurt() {
    let walls = [([-160.0, 0.0, -200.0], [-150.0, 400.0, 1200.0]), ([150.0, 0.0, -200.0], [160.0, 400.0, 1200.0])];
    let Some(mut sim) = open(&walls) else { return };
    assert_eq!(count(&mut sim, at(8.2), Armor::Light, 200), [0; 3]);
}

#[test]
fn a_man_2_9_m_off_in_the_open_is_dead_every_time_in_any_armour() {
    let Some(mut sim) = open(&[]) else { return };
    for armor in [Armor::Light, Armor::Heavy] {
        assert_eq!(count(&mut sim, at(2.9), armor, 200)[0], 200, "{armor:?}");
    }
}

#[test]
fn nothing_at_5_m_and_beyond() {
    let Some(mut sim) = open(&[]) else { return };
    for meters in [5.0, 5.5, 12.0] {
        assert_eq!(count(&mut sim, at(meters), Armor::Light, 100), [0; 3], "{meters} m");
    }
    assert_eq!(burst(&mut sim, at(5.0), Actor::Player(0)), None);
}

#[test]
fn a_burst_throws_its_fragments_at_body_parts() {
    let Some(mut sim) = open(&[]) else { return };
    let mut parts = std::collections::HashMap::new();
    for _ in 0..1000 {
        let b = burst(&mut sim, at(3.4), Actor::Player(0)).unwrap();
        assert_eq!(b.parts.len(), 4);
        for (part, _) in b.parts {
            *parts.entry(format!("{part:?}")).or_insert(0usize) += 1;
        }
    }
    // Every part is hit now and then, the trunk and the legs more than the head
    assert_eq!(parts.len(), 7, "{parts:?}");
    let of = |p: BodyPart| parts[&format!("{p:?}")];
    assert!(of(BodyPart::LeftLeg) > of(BodyPart::Head) && of(BodyPart::Torso) > of(BodyPart::Head), "{parts:?}");
}

#[test]
fn a_hurt_man_is_stunned_and_an_unhurt_one_is_not() {
    let Some(mut sim) = open(&[]) else { return };
    let mut seen = [0usize; 2];
    for _ in 0..500 {
        let [_, hurt, stunned] = blast(&mut sim, at(4.6), Armor::Heavy);
        assert_eq!(hurt, stunned);
        seen[usize::from(hurt)] += 1;
    }
    assert!(seen[0] > 0 && seen[1] > 0, "{seen:?}");
}

#[test]
fn heavy_armour_saves_men_at_4_m() {
    let Some(mut sim) = open(&[]) else { return };
    let (none, heavy) = (count(&mut sim, at(4.0), Armor::Light, 1000), count(&mut sim, at(4.0), Armor::Heavy, 1000));
    assert!(none[1] > heavy[1] + 30 || none[0] > heavy[0] + 30, "{none:?} {heavy:?}");
}

/// The body and the eyes behind cover with the low part of him showing: nothing, though the frag is 2 m off
#[test]
fn a_man_with_only_a_leg_showing_is_unhurt() {
    let wall = ([-500.0, 45.0, 95.0], [500.0, 400.0, 105.0]);
    let Some(mut sim) = open(&[wall]) else { return };
    let c = [0.0, 10.0, 200.0];
    let points = sim.blast_samples(Actor::Player(0));
    assert!(sim.blast_clear(None, c, points[2]) && !sim.blast_clear(None, c, points[1]), "the low point alone shows");
    assert_eq!(count(&mut sim, c, Armor::Light, 200), [0; 3]);
    assert!(!sim.frag_endangers("Grenade", c, 0, 0, sim.players[0].player.pos));
}

#[test]
fn a_man_with_only_his_eyes_showing_is_hurt() {
    let wall = ([-500.0, 0.0, 95.0], [500.0, 140.0, 105.0]);
    let Some(mut sim) = open(&[wall]) else { return };
    let c = [0.0, EYES, 200.0];
    assert!(sim.blast_clear(None, c, [0.0, EYES, 0.0]) && !sim.blast_clear(None, c, [0.0, MIDDLE, 0.0]));
    // Judged by the middle of his body, a little over 2 m off: dead
    assert_eq!(count(&mut sim, c, Armor::Light, 100)[0], 100);
    let b = burst(&mut sim, c, Actor::Player(0)).unwrap();
    assert_eq!(b.lines, [FragLine::Stopped, FragLine::Clear]);
}

#[test]
fn a_shut_metal_door_stops_it_and_a_wooden_one_halves_it() {
    for meters in [2.0, 4.0] {
        // The leaf is at the origin's depth and the man 1 m behind it
        let c = [0.0, MIDDLE, 100.0 - meters * 100.0];
        for (code, open_leaf) in [("met", false), ("wod", false), ("met", true)] {
            let Some((mut sim, _)) = made_with(crate::door::Toughness::Indestructible, code, 200.0) else { return };
            rules_on(&mut sim);
            if open_leaf {
                sim.door_states[0].open = 1.0;
                sim.world.set_door_open(0, 1.0);
            }
            let got = burst(&mut sim, c, Actor::Player(0));
            let dead = count(&mut sim, c, Armor::Light, 200)[0];
            match (code, open_leaf) {
                ("met", false) => assert_eq!((got, dead), (None, 0), "{meters} m, metal"),
                ("wod", false) => {
                    let got = got.unwrap();
                    assert!(!got.kills && got.lines == [FragLine::Wood; 2], "{meters} m, wood: {got:?}");
                    assert_eq!((got.parts.len(), got.share), if meters < 3.0 { (2, 0.5) } else { (1, 0.25) }, "{meters} m, wood");
                }
                _ => assert_eq!(got.unwrap().kills, meters < 3.0, "{meters} m, open"),
            }
        }
    }
}

/// The same place and seed: the player's man, a man the AI plays and a terrorist get the same burst
#[test]
fn every_man_gets_the_same_frag() {
    let mut got = Vec::new();
    for who in 0..3 {
        let Some(mut sim) = open(&[]) else { return };
        let actor = match who {
            0 => Actor::Player(0),
            1 => {
                sim.players[0].ai_played = true;
                Actor::Player(0)
            }
            _ => {
                sim.npcs = vec![characters::Npc::default()];
                Actor::Npc(0)
            }
        };
        got.push(burst(&mut sim, at(3.4), actor).unwrap());
    }
    assert_eq!(got[0], got[1]);
    assert_eq!(got[0], got[2]);
}

#[test]
fn a_terrorist_dies_near_is_wounded_farther_and_is_left_alone_past_5_m() {
    let Some(mut sim) = open(&[]) else { return };
    sim.players[0].player.pos = [3000.0, 0.0, 0.0];
    let hurt = |sim: &mut Sim, meters: f32| {
        let mut n = [0usize; 2];
        for _ in 0..200 {
            sim.npcs = vec![characters::Npc::default()];
            sim.frag_blast = true;
            sim.explosion_damage(at(meters), None, BY, None, "Grenade", None, &mut Vec::new());
            let h = &sim.npcs[0].health;
            n[0] += usize::from(h.is_dead());
            n[1] += usize::from(h.is_dead() || h.wounds > 0);
        }
        n
    };
    assert_eq!(hurt(&mut sim, 2.9)[0], 200);
    assert!(hurt(&mut sim, 3.4)[1] > 100);
    assert_eq!(hurt(&mut sim, 5.5), [0, 0]);
}

#[test]
fn the_men_who_judge_a_frag_go_by_5_m_and_the_two_lines() {
    let Some(sim) = open(&[]) else { return };
    assert_eq!(sim.frag_reach_units(), 500.0);
    let feet = sim.players[0].player.pos;
    let chest = [0.0, MIDDLE, 0.0];
    for (meters, near) in [(4.0, true), (4.9, true), (5.1, false), (8.0, false)] {
        assert_eq!(sim.frag_endangers("Grenade", at(meters), 0, 0, feet), near, "{meters} m");
        assert_eq!(sim.frag_would_reach(at(meters), Actor::Player(0), chest), near, "{meters} m");
    }
}

#[test]
fn the_log_says_the_distance_the_lines_and_each_fragment() {
    let Some(mut sim) = open(&[]) else { return };
    heal(&mut sim, Armor::Heavy);
    let mut ev = Vec::new();
    sim.frag_blast = true;
    sim.explosion_damage(at(3.4), None, BY, None, "Grenade", None, &mut ev);
    let lines: Vec<String> = ev.into_iter().filter_map(|e| match e {
        Event::Log(line) if line.contains(" frag at player 0") => Some(line),
        _ => None,
    }).collect();
    assert!(lines[0].contains("3.4 m, body Clear, eyes Clear, 4 fragments at 80%"), "{lines:?}");
    assert!(lines[1..].iter().all(|l| l.contains("fragment to the ")) && lines.len() >= 2, "{lines:?}");
}

/// The table of the report: of 1000 frags on an unhurt man, how many leave him dead, down, hurt or unhurt
#[test]
fn print_the_shares() {
    let Some(mut sim) = open(&[]) else { return };
    for armor in [Armor::Light, Armor::Heavy] {
        for meters in [3.1, 3.5, 4.0, 4.5, 4.9] {
            let (mut dead, mut down, mut hurt) = (0, 0, 0);
            for _ in 0..1000 {
                heal(&mut sim, armor);
                let mut ev = Vec::new();
                sim.frag_blast = true;
                sim.explosion_damage(at(meters), None, BY, None, "Grenade", None, &mut ev);
                let p = &sim.players[0];
                let downed = p.respawn_at.is_some() || p.hp <= 0.0;
                let killed = downed && ev.iter().any(|e| matches!(e, Event::Log(l) if l.contains("fragment to the ") && l.ends_with("Dead")));
                dead += usize::from(killed);
                down += usize::from(downed && !killed);
                hurt += usize::from(!downed && p.hp < PLAYER_HP);
            }
            println!("{meters} m {armor:?}: dead {dead} down {down} hurt {hurt} unhurt {}", 1000 - dead - down - hurt);
        }
    }
}

/// Signed degrees of a yaw, -180 up to 180
fn turned(yaw: f32) -> f32 {
    (yaw + 180.0).rem_euclid(360.0) - 180.0
}

/// How many fragments of a blast the log says wounded
fn wounded(ev: &[Event]) -> usize {
    ev.iter().filter(|e| matches!(e, Event::Log(l) if l.contains("fragment to the ") && l.ends_with("Wounded"))).count()
}

/// Several fragments of one burst: one aim kick and one stun, for the man a player or the AI plays
#[test]
fn a_burst_kicks_and_stuns_a_player_once() {
    for ai in [false, true] {
        let Some(mut sim) = open(&[]) else { return };
        (sim.bullet_stun, sim.players[0].ai_played) = (true, ai);
        let mut several = 0;
        for _ in 0..300 {
            heal(&mut sim, Armor::Heavy);
            (sim.players[0].look, sim.players[0].kicked) = ((0, 0), None);
            let mut ev = Vec::new();
            sim.frag_blast = true;
            sim.explosion_damage(at(3.4), None, BY, None, "Grenade", None, &mut ev);
            several += usize::from(wounded(&ev) > 1);
            let stuns = ev.iter().filter(|e| matches!(e, Event::Stunned { .. })).count();
            assert!(stuns <= 1, "{stuns} stuns in one burst");
            let yaw = turned(dequantize(sim.players[0].look.0));
            assert!(yaw.abs() <= 30.1, "kicked {yaw} degrees by one burst");
        }
        assert!(several > 0);
    }
}

#[test]
fn a_burst_kicks_a_character_once() {
    let Some(mut sim) = open(&[]) else { return };
    sim.bullet_stun = true;
    sim.players[0].player.pos = [3000.0, 0.0, 0.0];
    let mut several = 0;
    for _ in 0..300 {
        sim.npcs = vec![characters::Npc::default()];
        sim.npcs[0].armor = BodyArmor { chest: Armor::Heavy, abdomen: Armor::Heavy, legs: Armor::Heavy, head: Armor::Heavy };
        let mut ev = Vec::new();
        sim.frag_blast = true;
        sim.explosion_damage(at(3.4), None, BY, None, "Grenade", None, &mut ev);
        several += usize::from(wounded(&ev) > 1);
        let yaw = turned(sim.npcs[0].yaw);
        assert!(yaw.abs() <= 30.1, "kicked {yaw} degrees by one burst");
    }
    assert!(several > 0);
}

/// A man with no mind, as a hostage is, is stunned by the burst that hurts him, though no fragment of it stuns by the
/// chart: here none can, with no pistol record to read
#[test]
fn a_hurt_man_with_no_mind_is_stunned() {
    let Some(mut sim) = open(&[]) else { return };
    sim.bullet_stun = true;
    sim.frag_round = std::cell::OnceCell::from(None::<String>);
    sim.players[0].player.pos = [3000.0, 0.0, 0.0];
    let mut hurt = 0;
    for _ in 0..200 {
        sim.npcs = vec![characters::Npc::default()];
        sim.frag_blast = true;
        sim.explosion_damage(at(4.0), None, BY, None, "Grenade", None, &mut Vec::new());
        let h = &sim.npcs[0].health;
        if !h.is_dead() && h.hp < 100.0 {
            hurt += 1;
            assert!(sim.stun_level(Actor::Npc(0)) > 0, "hurt and not stunned");
        }
    }
    assert!(hurt > 0);
}

/// With no pistol record to read, a fragment still takes health by its strength, half of it behind a wooden door
#[test]
fn with_no_pistol_record_a_fragment_goes_by_its_strength() {
    let lost = |sim: &mut Sim, c: V3| {
        let (mut most, mut hurt) = (0.0f32, 0);
        for _ in 0..300 {
            blast(sim, c, Armor::Light);
            let lost = PLAYER_HP - sim.players[0].hp;
            most = most.max(lost);
            hurt += usize::from(lost > 0.0);
        }
        assert!(hurt > 0);
        most
    };
    let Some(mut sim) = open(&[]) else { return };
    sim.frag_round = std::cell::OnceCell::from(None::<String>);
    // One fragment at a twentieth of its strength
    let most = lost(&mut sim, at(4.9));
    assert!(most <= PLAYER_HP * 0.05 + 0.1, "{most}");
    // One at a quarter, through the wood
    let Some((mut door, _)) = made_with(crate::door::Toughness::Indestructible, "wod", 200.0) else { return };
    rules_on(&mut door);
    door.frag_round = std::cell::OnceCell::from(None::<String>);
    let most = lost(&mut door, [0.0, MIDDLE, -300.0]);
    assert!(most <= PLAYER_HP * 0.25 + 0.1, "{most}");
    // And a character's
    sim.players[0].player.pos = [3000.0, 0.0, 0.0];
    for _ in 0..300 {
        sim.npcs = vec![characters::Npc::default()];
        sim.frag_blast = true;
        sim.explosion_damage(at(4.9), None, BY, None, "Grenade", None, &mut Vec::new());
        let hp = sim.npcs[0].health.hp;
        assert!(hp >= 100.0 * 0.95 - 0.1, "{hp}");
    }
}

/// A man on a ledge or a ladder is judged at the middle and the eyes of the body as it is drawn, not as he stands
#[test]
fn a_climbing_man_is_judged_as_he_is_drawn() {
    use crate::ledge::{Band, Ledge, Travel};
    let Some(mut sim) = open(&[]) else { return };
    let Some(chars) = Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc") else { return };
    sim.characters = Some(chars);
    sim.ladders.clear();
    let standing = sim.frag_tries(0);
    // Where the hips and the head of the players' body are in `motion` at `frame`, its man at the origin
    let drawn = |sim: &Sim, motion: &str, frame: f32| {
        let chars = sim.characters.as_ref().unwrap();
        let rig = chars.rig.as_ref().unwrap();
        let (root, rots) = chars.motions[motion].sample(frame);
        let bones = rig.skeleton.pose([0.0, root[1], 0.0], &rots);
        let place = combat::Placement { pos: [0.0; 3], yaw_deg: 0.0, scale: [1.0; 3] };
        ["Hips", "Head"].map(|name| place.to_world(bones[rig.skeleton.bones.iter().position(|b| b.name.eq_ignore_ascii_case(name)).unwrap()].pos))
    };
    let same = |got: &[V3], want: [V3; 2]| {
        assert!(dist3(want[0], standing[0]) > 5.0 || dist3(want[1], standing[1]) > 5.0, "the pose is the standing one: {want:?}");
        for k in 0..2 {
            assert!(dist3(got[k], want[k]) < 0.1, "{got:?}, drawn {want:?}");
        }
    };
    let travel = Travel { frames: 100.0, forward: 0.0, up: 0.0 };
    let ledge = Ledge { band: Band::ClamHi, travel, facing: [0.0, 1.0], lift: 0.0, done: 30.0 };
    sim.players[0].climbing = Some(Climb { from: [0.0; 3], to: [0.0; 3], start: 0.0, ledge: Some(ledge) });
    same(&sim.frag_tries(0), drawn(&sim, "clam_hi", 30.0));
    sim.players[0].climbing = None;
    let on = OnLadder { index: 0, phase: Phase::On { y: 0.0 }, lateral: 0.0, going_up: true };
    sim.players[0].ladder = Some(on);
    let (name, _) = crate::ladder::pose_of(on, sim.time, sim.motion_clock).unwrap();
    let frames = sim.characters.as_ref().unwrap().motions[name].frames as f32;
    same(&sim.frag_tries(0), drawn(&sim, name, crate::ladder::climb_frame(0.0, true, frames)));
    // A character on a ladder: the eyes of the drawn head
    sim.players[0].ladder = None;
    sim.npcs = vec![characters::Npc::default()];
    sim.npcs[0].ladder = Some(on);
    let body = sim.blast_samples(Actor::Npc(0));
    assert_eq!(sim.frag_points(Actor::Npc(0)), [body[1], body[0]]);
}
