//! The event log's words on rounds and blasts that did no harm: whom an operative meant to hit,
//! whom a round went close by, and whom a blast reached

use crate::sim::{Shooter, V3};
use std::rc::Rc;
use crate::eventlog::{Actor, Line, Near, Target, Trace};
use crate::mission::Stance;
use super::tests::{HUMAN, level, room, stand, terrorist_at};

#[test]
fn a_shot_line_says_the_part_meant_and_the_men_it_passed_only_when_there_are_any() {
    let shot = |line: Line| Trace::Shot { t: 1.0, shooter: Actor::Player(2), from: [0.0; 3], dir: [0.0, 0.0, 1.0], weapon: "w".into(), hits: vec![Target::Miss], line: Some(Box::new(line)) }.to_json();
    let plain = shot(Line::default());
    assert!(plain.ends_with("\"passed\":[],\"end\":null}"), "{plain}");
    let near = vec![Near { npc: 40, off: 12.4, along: 586.0, stance: "Kneel", aiming: true, motion: Some("tar_c2") }, Near { npc: 3, off: 90.0, along: 100.0, stance: "Stand", aiming: false, motion: None }];
    let full = shot(Line { meant_part: Some("chest"), near, ..Line::default() });
    let tail = "\"end\":null,\"meant_part\":\"chest\",\"near\":[{\"id\":\"n40\",\"off\":12,\"stance\":\"Kneel\",\"aiming\":true,\"motion\":\"tar_c2\"},{\"id\":\"n3\",\"off\":90,\"stance\":\"Stand\",\"aiming\":false,\"motion\":null}]}";
    assert!(full.ends_with(tail), "{full}");
    assert_eq!(&full[..full.len() - tail.len()], &plain[..plain.len() - "\"end\":null}".len()]);
}

#[test]
fn a_blast_line_names_the_men_left_unhurt_and_the_stuns_given() {
    let blast = Trace::Blast { t: 2.0, by: Some(Actor::Player(0)), kind: "Flashbang".into(), at: [1.0, 2.0, 3.0], unhurt: vec![Actor::Npc(4)], stunned: vec![(Actor::Npc(4), "stunned"), (Actor::Player(1), "dazed")] };
    assert_eq!(blast.to_json(), "{\"t\":2.00,\"event\":\"blast\",\"by\":\"p0\",\"kind\":\"Flashbang\",\"at\":[1,2,3],\"unhurt\":[\"n4\"],\"stunned\":[{\"id\":\"n4\",\"stun\":\"stunned\"},{\"id\":\"p1\",\"stun\":\"dazed\"}]}");
    assert_eq!((blast.name(), blast.time()), ("blast", 2.0));
}

/// The box room, one member of each kind of AI, and a terrorist in front of him
fn rounds_of_the_squad(elite: bool) -> Vec<Line> {
    let (mut sim, mut squad) = room(1);
    let gun = Rc::new(crate::weapon::parse("ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n").unwrap());
    let slot = squad.members()[0].slot;
    sim.arm(HUMAN, &[(gun.clone(), 3)]);
    sim.arm(slot, &[(gun, 3)]);
    if elite {
        squad.set_ai(crate::sim::squad::RainbowAi::Elite, 3);
    }
    sim.npcs.push(terrorist_at([-200.0, 0.0, 480.0]));
    sim.trace_on = true;
    let mut lines = Vec::new();
    for _ in 0..240 {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        for t in std::mem::take(&mut sim.trace) {
            if let Trace::Shot { shooter: Actor::Player(s), line: Some(line), .. } = t {
                if s == slot {
                    lines.push(*line);
                }
            }
        }
    }
    lines
}

#[test]
fn an_operatives_round_names_whom_he_meant_to_hit_and_where() {
    for elite in [true, false] {
        let lines = rounds_of_the_squad(elite);
        assert!(!lines.is_empty(), "elite {elite}: no round fired");
        for line in lines {
            assert_eq!(line.aimed_at, Some(Actor::Npc(0)), "elite {elite}");
            assert!(line.chest.is_some() && matches!(line.meant_part, Some("chest" | "head" | "low")), "elite {elite}: {:?}", line.meant_part);
        }
    }
}

/// A kneeling terrorist where the owner's was, the player where the man who missed him stood, and
/// one round of the player's `aside` units to the side of his chest
fn one_round_at_him(aside: f32) -> Option<(usize, Line)> {
    let (mut sim, _) = level("bt02")?;
    sim.characters.as_ref()?;
    let i = sim.npcs.iter().position(|n| n.mind.is_some())?;
    let man: V3 = [31296.0, 32764.0, 34504.0];
    (sim.npcs[i].pos, sim.npcs[i].floor, sim.npcs[i].stance, sim.npcs[i].aiming, sim.npcs[i].walking) = (man, man[1], Some(Stance::Kneel), true, false);
    let eye: V3 = [31373.0, 32914.0, 33922.0];
    sim.players[0].player.pos = [eye[0], man[1], eye[2]];
    sim.trace_on = true;
    let way = [man[0] - eye[0], man[1] + 81.0 - eye[1], man[2] - eye[2]];
    let flat = way[0].hypot(way[2]);
    let to = [way[0] - way[2] / flat * aside, way[1], way[2] + way[0] / flat * aside];
    let long = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
    let mut events = Vec::new();
    sim.bullet(eye, to.map(|w| w / long), Shooter::Player(0), &mut events);
    let line = sim.trace.iter().find_map(|t| match t { Trace::Shot { line, .. } => line.clone(), _ => None })?;
    Some((i, *line))
}

#[test]
fn a_round_that_goes_close_by_a_man_says_by_how_much_and_how_he_stood() {
    let Some((i, line)) = one_round_at_him(60.0) else { return };
    let near = line.near.iter().find(|n| n.npc == i).unwrap_or_else(|| panic!("{:?}", line.near));
    assert!(near.off > 0.0 && near.off < 60.0, "{near:?}");
    assert_eq!((near.stance, near.aiming, near.motion), ("Kneel", true, None));
    assert!((near.along - 586.0).abs() < 60.0, "{near:?}");
}

#[test]
fn a_round_that_strikes_him_or_passes_far_off_says_nothing_of_him() {
    let Some((i, hit)) = one_round_at_him(0.0) else { return };
    assert!(hit.near.iter().all(|n| n.npc != i), "{:?}", hit.near);
    let Some((i, far)) = one_round_at_him(300.0) else { return };
    assert!(far.near.iter().all(|n| n.npc != i), "{:?}", far.near);
}

#[test]
fn a_flash_names_the_man_it_stunned_and_left_unhurt() {
    let Some((mut sim, _)) = level("bt02") else { return };
    let Some(i) = sim.npcs.iter().position(|n| n.mind.is_some()) else { return };
    let man: V3 = [31296.0, 32764.0, 34504.0];
    (sim.npcs[i].pos, sim.npcs[i].floor) = (man, man[1]);
    (sim.trace_on, sim.blast_rules) = (true, true);
    let mut events = Vec::new();
    let by = sim.occupant(0);
    sim.flashbang([man[0], man[1] + 100.0, man[2] - 200.0], None, by, None, "Flashbang", &mut events);
    let found = sim.trace.iter().find_map(|t| match t { Trace::Blast { unhurt, stunned, .. } => Some((unhurt.clone(), stunned.clone())), _ => None });
    let (unhurt, stunned) = found.expect("a blast line");
    assert!(unhurt.contains(&Actor::Npc(i)), "{unhurt:?}");
    assert!(stunned.iter().any(|(who, _)| *who == Actor::Npc(i)), "{stunned:?}");
}
