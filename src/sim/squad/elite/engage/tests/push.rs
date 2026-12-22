use super::super::super::tests::{HUMAN, room, stand, terrorist_at};
use super::super::super::Squad;
use super::super::{RainbowAi, Switches};
use super::super::super::flat;
use super::*;
use crate::sim::TICK;
use std::rc::Rc;

fn gun() -> Rc<crate::weapon::Weapon> {
    let text = "ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n";
    Rc::new(crate::weapon::parse(text).unwrap())
}

fn armed_room(n: usize, switches: Switches) -> (Sim, Squad) {
    let (mut sim, mut squad) = room(n);
    sim.arm(HUMAN, &[(gun(), 3)]);
    for m in squad.members() {
        sim.arm(m.slot, &[(gun(), 3)]);
    }
    squad.set_ai(RainbowAi::Elite, 3);
    squad.set_switches(switches);
    (sim, squad)
}

/// With one terrorist in view who never falls, the player standing: (ticks the first member had a
/// target, ticks he moved more than a hair, the distance he covered, shots he fired while moving)
fn fight(sim: &mut Sim, squad: &mut Squad, slot: usize, observed: bool) -> (usize, usize, f32, usize) {
    sim.npcs.push(terrorist_at([-200.0, 0.0, 480.0]));
    let (mut engaged, mut moved, mut way, mut fired_moving) = (0, 0, 0.0, 0);
    let mut last = sim.players[slot].player.pos;
    // Let him come to his place first, then count
    for tick in 0..((6.0 / TICK) as usize) {
        sim.npcs[0].health = crate::combat::Health::new();
        let input = stand(sim);
        let events = squad.tick(sim, HUMAN, input);
        let now = sim.players[slot].player.pos;
        let step = flat(last, now);
        last = now;
        let team = if observed { &squad.others[0] } else { &*squad };
        let has = team.members().iter().find(|m| m.slot == slot).is_some_and(|m| m.target.is_some());
        if tick as f32 * TICK < 2.0 || !has {
            continue;
        }
        engaged += 1;
        moved += usize::from(step > 0.1);
        way += step;
        fired_moving += usize::from(step > 0.1 && events.iter().any(|e| matches!(e, crate::sim::Event::Shot { player, .. } if *player == slot)));
    }
    (engaged, moved, way, fired_moving)
}

// Owner 2026-12-16: "they should always be moving and shooting, a stationary target is a dead target"
#[test]
fn an_engaged_elite_member_keeps_moving_while_he_fires() {
    let (mut sim, mut squad) = armed_room(1, Switches::default());
    let slot = squad.members()[0].slot;
    let (engaged, moved, way, fired_moving) = fight(&mut sim, &mut squad, slot, false);
    println!("push on: engaged {engaged} moved {moved} way {way} fired_moving {fired_moving}");
    assert!(engaged > 100, "he never took the terrorist on: {engaged}");
    assert!(moved * 10 >= engaged * 8, "he stood still in {} of {engaged} ticks", engaged - moved);
    assert!(fired_moving > 0, "he never fired on the move");
}

#[test]
fn with_push_off_an_engaged_elite_member_stops_to_fight() {
    let (mut sim, mut squad) = armed_room(1, Switches { push: false, ..Switches::default() });
    let slot = squad.members()[0].slot;
    let (engaged, moved, ..) = fight(&mut sim, &mut squad, slot, false);
    assert!(engaged > 100, "{engaged}");
    assert!(moved * 10 < engaged * 3, "he moved in {moved} of {engaged} ticks with push off");
}

// Player = AI = observer: the man who was the player's, watched, moves the same
#[test]
fn a_watched_elite_member_keeps_moving_while_he_fires() {
    let (mut sim, mut squad) = armed_room(2, Switches::default());
    assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
    squad.set_ai(RainbowAi::Elite, 3);
    squad.set_switches(Switches::default());
    // The former player is the first of the watched team, and the one to follow
    assert_eq!(squad.others[0].members()[0].slot, HUMAN);
    let (engaged, moved, way, fired_moving) = fight(&mut sim, &mut squad, HUMAN, true);
    println!("watched: engaged {engaged} moved {moved} way {way} fired_moving {fired_moving}");
    assert!(engaged > 100, "{engaged}");
    assert!(moved * 10 >= engaged * 8, "he stood still in {} of {engaged} ticks", engaged - moved);
    assert!(fired_moving > 0, "he never fired on the move");
}

// Fix round: a man on his way to a post fights as he goes; only one holding it stands
#[test]
fn rv_a_man_still_travelling_to_his_spot_is_not_at_a_post() {
    assert!(!super::super::moving::holding_post(false, Some(300.0)));
    assert!(super::super::moving::holding_post(false, Some(10.0)));
    assert!(super::super::moving::holding_post(true, Some(300.0)));
    assert!(!super::super::moving::holding_post(false, None));
}

// Fix round: a funnel guard's spot still to be reached is a goal, not a place he has got to
#[test]
fn rv_an_active_funnel_guard_goal_is_somewhere_to_go() {
    // Within the follow tolerance of the spot, but it is not yet reached
    assert!(!nowhere_to_go(true, true, Some(100.0), 135.0));
    assert!(!nowhere_to_go(true, false, Some(100.0), 135.0));
    assert!(nowhere_to_go(false, false, Some(100.0), 135.0));
    assert!(nowhere_to_go(false, true, Some(500.0), 135.0));
    assert!(nowhere_to_go(false, false, None, 135.0));
    assert!(!nowhere_to_go(false, false, Some(500.0), 135.0));
}

// Fix round: a strafe is walked only where a body can: never off the floor
#[test]
fn rv_a_body_walks_only_where_the_floor_goes_on() {
    let (sim, _) = armed_room(1, Switches::default());
    let feet = [-150.0, 0.0, -350.0];
    assert!(walkable(&sim, feet, [-150.0, 0.0, -290.0]), "the floor of the room");
    assert!(!walkable(&sim, feet, [90000.0, 0.0, 90000.0]), "no floor out there");
}

// Fix round: nor across a line of fire
#[test]
fn rv_a_strafe_never_crosses_a_teammates_line_of_fire() {
    let (sim, _) = armed_room(1, Switches::default());
    let feet = [-150.0, 0.0, -350.0];
    let (eye, aim) = ([-150.0, 165.0, -350.0], [-150.0, 100.0, 300.0]);
    let a = step_aside(&sim, feet, eye, 0.0, aim, 1.0, false);
    let b = step_aside(&sim, feet, eye, 0.0, aim, -1.0, false);
    assert!(flat(a, b) > 100.0, "the two ways: {a:?} {b:?}");
    let through = |at: V3| (3usize, [at[0], 165.0, -600.0], [at[0], 100.0, 600.0]);
    assert!(crosses_a_lane(&sim, 7, feet, a, &[through(a)]));
    assert!(!crosses_a_lane(&sim, 3, feet, a, &[through(a)]), "his own line is no one else's");
    // The side he chose is crossed by a line: he takes the other
    let got = strafe_goal(&sim, 7, feet, eye, 0.0, aim, 1.0, false, &[through(a)]).expect("the other way is free");
    assert_eq!(got.1, -1.0);
    assert!(flat(got.0, b) < 1.0, "{:?} is not {b:?}", got.0);
    // Both crossed: he does not strafe at all
    assert!(strafe_goal(&sim, 7, feet, eye, 0.0, aim, 1.0, false, &[through(a), through(b)]).is_none());
}
