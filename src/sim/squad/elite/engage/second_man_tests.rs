use super::super::super::tests::{HUMAN, room, stand, terrorist_at};
use super::super::super::Squad;
use super::super::RainbowAi;
use super::*;
use crate::sim::{Event, TICK};
use std::rc::Rc;

type V3 = [f32; 3];

/// A gun with every fire mode, as the MP5's file has it
fn gun() -> Rc<crate::weapon::Weapon> {
    let text = "ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n";
    Rc::new(crate::weapon::parse(text).unwrap())
}

/// The box room with `n` elite members, each carrying `gun()`, and the player too
fn armed_room(n: usize) -> (Sim, Squad) {
    let (mut sim, mut squad) = room(n);
    sim.arm(HUMAN, &[(gun(), 3)]);
    for m in squad.members() {
        sim.arm(m.slot, &[(gun(), 3)]);
    }
    squad.set_ai(RainbowAi::Elite, 3);
    (sim, squad)
}

/// Seconds from the start to each fighter's (`slots`) first shot in `seconds`, with the drill of
/// every member held off the whole time, as a long wait would hold it: `None` for one who never fired
fn first_shots(sim: &mut Sim, squad: &mut Squad, slots: &[usize], seconds: f32) -> Vec<Option<f32>> {
    let start = sim.time;
    let mut first = vec![None; slots.len()];
    // Side by side, 150 apart, none in another's line to a terrorist across the room, kept there
    let spots: Vec<V3> = slots.iter().enumerate().map(|(k, _)| [-150.0 + 150.0 * k as f32, 0.0, -350.0]).collect();
    for _ in 0..(seconds / TICK) as usize {
        for (&slot, spot) in slots.iter().zip(&spots) {
            let y = sim.players[slot].player.pos[1];
            sim.players[slot].player = crate::collision::Player { on_ground: true, ..crate::collision::Player::new([spot[0], y, spot[2]]) };
        }
        if !slots.contains(&HUMAN) {
            let y = sim.players[HUMAN].player.pos[1];
            sim.players[HUMAN].player = crate::collision::Player { on_ground: true, ..crate::collision::Player::new([420.0, y, -420.0]) };
        }
        let input = stand(sim);
        for e in squad.tick(sim, HUMAN, input) {
            if let Event::Shot { player, .. } = e {
                if let Some(k) = slots.iter().position(|&s| s == player) {
                    first[k].get_or_insert(sim.time - start);
                }
            }
        }
        // Held off after each tick: a drill begun on meeting him waits at least a reaction, so
        // nothing goes before it is held
        let now = sim.time;
        let mut hold = |team: &mut Squad| {
            if let Some(st) = team.elite.as_mut() {
                for mind in &mut st.minds {
                    mind.engage.next_at = now + 100.0;
                }
            }
        };
        hold(squad);
        squad.others.iter_mut().for_each(&mut hold);
    }
    first
}

// The owner (2026-12-12): "if the first man hesitates the second man should take shots also if
// there is only one target in the room as second failure contingency". Every man's drill is held
// off here, as a long wait would: with the one terrorist in view each fires once another has held
// a clear shot for SECOND_MAN_WAIT; alone, or with two in view, none does.
#[test]
fn a_second_man_fires_when_the_first_hesitates_at_the_one_terrorist() {
    let (mut sim, mut squad) = armed_room(2);
    let slots: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
    sim.npcs.push(terrorist_at([-200.0, 0.0, 480.0]));
    let first = first_shots(&mut sim, &mut squad, &slots, 3.0);
    println!("first shots {first:?}");
    // The second man fires, once the first has held a clear shot for the wait and not fired
    let soonest = first.iter().flatten().copied().fold(f32::MAX, f32::min);
    assert!(soonest >= SECOND_MAN_WAIT - 0.1 && soonest <= SECOND_MAN_WAIT + 0.5, "{first:?}");
}

#[test]
fn with_no_one_to_cover_for_him_a_man_held_by_his_drill_waits() {
    // Alone: there is no second man
    let (mut sim, mut squad) = armed_room(1);
    let slots: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
    sim.npcs.push(terrorist_at([-200.0, 0.0, 480.0]));
    assert_eq!(first_shots(&mut sim, &mut squad, &slots, 3.0), [None]);
    // Two terrorists in view: it is not the one
    let (mut sim, mut squad) = armed_room(2);
    let slots: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
    sim.npcs.push(terrorist_at([-200.0, 0.0, 480.0]));
    sim.npcs.push(terrorist_at([200.0, 0.0, 480.0]));
    assert_eq!(first_shots(&mut sim, &mut squad, &slots, 3.0), [None, None]);
}

// Player = AI = observer: the man who was the player's, watched, is one of the AI's, and the rule
// is the same for him
#[test]
fn the_second_man_rule_holds_while_watching() {
    let (mut sim, mut squad) = armed_room(2);
    sim.npcs.push(terrorist_at([-200.0, 0.0, 480.0]));
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    assert!(squad.observing());
    // As every frame does: the team the watched man is on is the AI's own, the elite's
    squad.set_ai(RainbowAi::Elite, 3);
    let slots: Vec<usize> = squad.others[0].members().iter().map(|m| m.slot).collect();
    assert_eq!(slots.len(), 3, "the watched man and his two: {slots:?}");
    let first = first_shots(&mut sim, &mut squad, &slots, 3.0);
    println!("watching, first shots {first:?}");
    let soonest = first.iter().flatten().copied().fold(f32::MAX, f32::min);
    assert!(soonest >= SECOND_MAN_WAIT - 0.1 && soonest <= SECOND_MAN_WAIT + 0.5, "{first:?}");
}
