use super::super::super::tests::{HUMAN, room, stand, terrorist_at};
use super::super::super::Squad;
use super::super::{RainbowAi, Switches};
use super::super::super::flat;
use super::*;
use crate::sim::TICK;
use std::rc::Rc;

fn gun() -> Rc<crate::weapon::Weapon> {
    gun_running_at("14.83")
}

/// `gun` with this figure for its spread on the run
fn gun_running_at(run: &str) -> Rc<crate::weapon::Weapon> {
    let text = "ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n".replace("14.83", run);
    Rc::new(crate::weapon::parse(&text).unwrap())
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

/// An elite man ordered to a point, with friendly fire on, and a friend who stays pressed against
/// him on the side of the one terrorist: (the nearest he came to the point, shots he fired, whether
/// he still holds the terrorist)
fn blocked_on_his_way(observed: bool) -> (f32, usize, bool) {
    use super::super::super::Order;
    let (mut sim, mut squad) = armed_room(if observed { 2 } else { 1 }, Switches::default());
    (sim.gun_handling, sim.friendly_fire) = (true, true);
    let (slot, friend) = if observed {
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        squad.set_ai(RainbowAi::Elite, 3);
        squad.set_switches(Switches::default());
        (HUMAN, squad.others[0].members()[1].slot)
    } else {
        (squad.members()[0].slot, HUMAN)
    };
    let terrorist = [-200.0, 0.0, 480.0];
    sim.npcs.push(terrorist_at(terrorist));
    sim.players[slot].player.pos = [-200.0, sim.players[slot].player.pos[1], 0.0];
    let point = [250.0, 0.0, -250.0];
    let order = Order::Go { point, reached: false };
    if observed { squad.others[0].order = order } else { squad.order = order }
    let (mut shots, mut held, mut closest) = (0, false, f32::MAX);
    for _ in 0..((8.0 / TICK) as usize) {
        sim.npcs[0].health = crate::combat::Health::new();
        let feet = sim.players[slot].player.pos;
        let (x, z) = (terrorist[0] - feet[0], terrorist[2] - feet[2]);
        let d = (x * x + z * z).sqrt();
        sim.players[friend].player.pos = [feet[0] + 8.0 * x / d, feet[1], feet[2] + 8.0 * z / d];
        let input = stand(&sim);
        let events = squad.tick(&mut sim, HUMAN, input);
        shots += events.iter().filter(|e| matches!(e, crate::sim::Event::Shot { player, .. } if *player == slot)).count();
        let team = if observed { &squad.others[0] } else { &squad };
        held = team.members().iter().find(|m| m.slot == slot).is_some_and(|m| m.target.is_some());
        closest = closest.min(flat(sim.players[slot].player.pos, point));
    }
    (closest, shots, held)
}

// A terrorist he cannot shoot from where he stands does not hold him there: he goes on to where
// his orders take him, and does not forget the man
#[test]
fn a_target_he_cannot_shoot_does_not_hold_an_elite_member_from_his_orders() {
    let (near, shots, held) = blocked_on_his_way(false);
    assert_eq!(shots, 0, "a friend is in his line");
    assert!(held, "he forgot the terrorist he sees");
    assert!(near <= super::super::super::POINT_ARRIVE, "never nearer his point than {near}");
}

#[test]
fn nor_a_watched_one() {
    let (near, shots, held) = blocked_on_his_way(true);
    assert_eq!(shots, 0, "a friend is in his line");
    assert!(held, "he forgot the terrorist he sees");
    assert!(near <= super::super::super::POINT_ARRIVE, "never nearer his point than {near}");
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
    let a = step_aside(&sim, 0, feet, eye, 0.0, aim, 1.0, false);
    let b = step_aside(&sim, 0, feet, eye, 0.0, aim, -1.0, false);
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

/// An elite man sent across the room with a terrorist far off in view, under the modern handling, with the spread by speed
/// on or off: (his fastest once he holds the man, shots he fired on the move, the nearest he came to the point)
fn crosses_under_fire(by_speed: bool, observed: bool) -> (f32, usize, f32) {
    use super::super::super::Order;
    let (mut sim, mut squad) = armed_room(if observed { 2 } else { 1 }, Switches::default());
    let slot = if observed {
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        squad.set_ai(RainbowAi::Elite, 3);
        squad.set_switches(Switches::default());
        HUMAN
    } else {
        squad.members()[0].slot
    };
    (sim.modern_handling, sim.bloom_by_speed) = (true, by_speed);
    // A gun that spreads wide on the run and little at a walk
    sim.arm(slot, &[(gun_running_at("30"), 3)]);
    sim.npcs.push(terrorist_at([420.0, 0.0, 480.0]));
    sim.players[slot].player.pos = [-450.0, sim.players[slot].player.pos[1], -460.0];
    let point = [450.0, 0.0, -460.0];
    let order = Order::Go { point, reached: false };
    if observed { squad.others[0].order = order } else { squad.order = order }
    let (mut fastest, mut shots, mut closest, mut since) = (0.0f32, 0, f32::MAX, 0);
    for _ in 0..((8.0 / TICK) as usize) {
        sim.npcs[0].health = crate::combat::Health::new();
        let input = stand(&sim);
        let events = squad.tick(&mut sim, HUMAN, input);
        let team = if observed { &squad.others[0] } else { &squad };
        let held = team.members().iter().find(|m| m.slot == slot).is_some_and(|m| m.target.is_some());
        since = if held { since + 1 } else { 0 };
        let speed = sim.players[slot].moved_speed;
        // Far from the point and a while after he first holds the man
        if since > 10 && flat(sim.players[slot].player.pos, point) > 150.0 {
            fastest = fastest.max(speed);
        }
        if speed > 1.0 {
            shots += events.iter().filter(|e| matches!(e, crate::sim::Event::Shot { player, .. } if *player == slot)).count();
        }
        closest = closest.min(flat(sim.players[slot].player.pos, point));
    }
    (fastest, shots, closest)
}

#[test]
fn a_man_who_fires_on_the_move_walks_for_a_shot_his_run_cannot_make_and_goes_on() {
    let walk = crate::sim::movement::ground_speed(crate::sim::movement::Movement::Walk);
    for observed in [false, true] {
        let (ran, _, was_closest) = crosses_under_fire(false, observed);
        assert!(ran > walk * 1.2, "without the rule he runs as he did ({observed}): {ran}");
        let (fastest, shots, closest) = crosses_under_fire(true, observed);
        assert!(fastest <= walk * 1.05, "observed {observed}: at {fastest}");
        assert!(shots > 0, "observed {observed}: no shot on the move");
        // The watched team's second man gets into his line, and he steps aside for him: there only that he is past half way
        let near_enough = if observed { 450.0 } else { was_closest + 50.0 };
        assert!(closest <= near_enough, "observed {observed}: got only to {closest} of his point, {was_closest} without the rule");
    }
}

/// The original team's man under the modern handling, on his way when the terrorist comes into view, still gets his shots
/// off with the spread by speed: he stands to fight as he did, and his spread narrows as he stops
#[test]
fn a_stock_man_on_his_way_gets_his_shots_off_under_modern_handling() {
    let (before, after) = (stock_crosses(false), stock_crosses(true));
    println!("stock shots, shots moving, seconds to the first: keys {before:?}, speed {after:?}");
    assert!(before.0 > 0 && after.0 > 0, "silent: {before:?} {after:?}");
}

/// The shots a stock man sent past a terrorist fires, those on the move among them, and when the first left
fn stock_crosses(by_speed: bool) -> (usize, usize, f32) {
    use super::super::super::Order;
    let (mut sim, mut squad) = armed_room(1, Switches::default());
    squad.set_ai(RainbowAi::Original, 3);
    (sim.modern_handling, sim.bloom_by_speed) = (true, by_speed);
    let slot = squad.members()[0].slot;
    sim.npcs.push(terrorist_at([-100.0, 0.0, 100.0]));
    sim.players[slot].player.pos = [-400.0, sim.players[slot].player.pos[1], -300.0];
    squad.order = Order::Go { point: [400.0, 0.0, -300.0], reached: false };
    let (mut shots, mut moving, mut first) = (0, 0, f32::NAN);
    for tick in 0..((8.0 / TICK) as usize) {
        sim.npcs[0].health = crate::combat::Health::new();
        let input = stand(&sim);
        let events = squad.tick(&mut sim, HUMAN, input);
        let now = events.iter().filter(|e| matches!(e, crate::sim::Event::Shot { player, .. } if *player == slot)).count();
        if now > 0 && first.is_nan() {
            first = tick as f32 * TICK;
        }
        shots += now;
        if sim.players[slot].moved_speed > 1.0 {
            moving += now;
        }
    }
    (shots, moving, first)
}

/// A gun wide at any speed but standing still
fn gun_wide_on_the_move() -> Rc<crate::weapon::Weapon> {
    let still = gun_running_at("30");
    let mut w = (*still).clone();
    w.gun.as_mut().expect("a gun").moving = [1.9, 3000.0, 3000.0, 3000.0, 3000.0];
    Rc::new(w)
}

/// A man at his place, with nowhere to go, and a terrorist far off whom a still man could hit and a walk could not:
/// the shots he fires, and the share of the time after he has had a second with him that he is on the move
fn waits_at_his_place(observed: bool) -> (usize, f32) {
    let (mut sim, mut squad) = armed_room(if observed { 2 } else { 1 }, Switches::default());
    let slot = if observed {
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        squad.set_ai(RainbowAi::Elite, 3);
        squad.set_switches(Switches::default());
        HUMAN
    } else {
        squad.members()[0].slot
    };
    (sim.modern_handling, sim.bloom_by_speed) = (true, true);
    sim.arm(slot, &[(gun_wide_on_the_move(), 3)]);
    sim.npcs.push(terrorist_at([400.0, 0.0, 480.0]));
    sim.players[slot].player.pos = [-450.0, sim.players[slot].player.pos[1], -460.0];
    let (mut shots, mut held, mut moved) = (0, 0, 0);
    for _ in 0..((6.0 / TICK) as usize) {
        sim.npcs[0].health = crate::combat::Health::new();
        let input = stand(&sim);
        let events = squad.tick(&mut sim, HUMAN, input);
        shots += events.iter().filter(|e| matches!(e, crate::sim::Event::Shot { player, .. } if *player == slot)).count();
        let team = if observed { &squad.others[0] } else { &squad };
        if team.members().iter().find(|m| m.slot == slot).is_some_and(|m| m.target.is_some()) {
            held += 1;
            moved += usize::from(held > 60 && sim.players[slot].moved_speed > 1.0);
        }
    }
    assert!(held > 200, "he never took the terrorist on: {held}");
    (shots, moved as f32 / (held - 60) as f32)
}

#[test]
fn a_man_with_nowhere_to_go_stops_for_a_shot_a_walk_cannot_make() {
    for observed in [false, true] {
        let (shots, moving) = waits_at_his_place(observed);
        println!("at his place ({observed}): {shots} shots, moving {moving:.2}");
        assert!(shots > 0 && moving < 0.2, "observed {observed}: {shots} shots, moving {moving} of the time");
    }
}

#[test]
fn a_man_crossing_under_fire_from_a_man_he_does_not_see_runs_on() {
    use super::super::super::Order;
    let walk = crate::sim::movement::ground_speed(crate::sim::movement::Movement::Walk);
    let (mut sim, mut squad) = armed_room(1, Switches::default());
    let slot = squad.members()[0].slot;
    (sim.modern_handling, sim.bloom_by_speed) = (true, true);
    sim.arm(slot, &[(gun_running_at("30"), 3)]);
    sim.npcs.push(terrorist_at([420.0, 0.0, 480.0]));
    sim.players[slot].player.pos = [-450.0, sim.players[slot].player.pos[1], -460.0];
    squad.order = Order::Go { point: [450.0, 0.0, -460.0], reached: false };
    let (mut fastest, mut since) = (0.0f32, 0);
    for _ in 0..((8.0 / TICK) as usize) {
        sim.npcs[0].health = crate::combat::Health::new();
        if let Some(mind) = squad.elite.as_mut().and_then(|st| st.minds.first_mut()) {
            mind.pinned.unseen_at = Some(sim.time);
        }
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        since = if squad.members()[0].target.is_some() { since + 1 } else { 0 };
        if since > 10 && flat(sim.players[slot].player.pos, [450.0, 0.0, -460.0]) > 150.0 {
            fastest = fastest.max(sim.players[slot].moved_speed);
        }
    }
    assert!(fastest > walk * 1.2, "he slowed to {fastest} under fire");
}

#[test]
fn once_slowed_for_a_man_he_stays_slow_half_a_second() {
    let mut slow = None;
    assert!(!slows_on(&mut slow, 1, false, 0.0));
    assert!(slows_on(&mut slow, 1, true, 0.0));
    assert!(slows_on(&mut slow, 1, false, 0.45), "he sped up at once");
    assert!(!slows_on(&mut slow, 1, false, 0.55));
    assert!(slows_on(&mut slow, 1, true, 1.0));
    assert!(!slows_on(&mut slow, 2, false, 1.1), "another man");
}

// A walk that could not make the shot either buys nothing: he keeps his run, and holds his fire
#[test]
fn a_man_on_his_way_runs_on_past_a_shot_a_walk_cannot_make() {
    use super::super::super::Order;
    let walk = crate::sim::movement::ground_speed(crate::sim::movement::Movement::Walk);
    let (mut sim, mut squad) = armed_room(1, Switches::default());
    let slot = squad.members()[0].slot;
    (sim.modern_handling, sim.bloom_by_speed) = (true, true);
    sim.arm(slot, &[(gun_wide_on_the_move(), 3)]);
    sim.npcs.push(terrorist_at([420.0, 0.0, 480.0]));
    sim.players[slot].player.pos = [-450.0, sim.players[slot].player.pos[1], -460.0];
    let point = [450.0, 0.0, -460.0];
    squad.order = Order::Go { point, reached: false };
    let (mut fastest, mut since, mut shots) = (0.0f32, 0, 0);
    for _ in 0..((8.0 / TICK) as usize) {
        sim.npcs[0].health = crate::combat::Health::new();
        let input = stand(&sim);
        let events = squad.tick(&mut sim, HUMAN, input);
        since = if squad.members()[0].target.is_some() { since + 1 } else { 0 };
        if since > 10 && flat(sim.players[slot].player.pos, point) > 300.0 {
            fastest = fastest.max(sim.players[slot].moved_speed);
            shots += events.iter().filter(|e| matches!(e, crate::sim::Event::Shot { player, .. } if *player == slot)).count();
        }
    }
    assert!(fastest > walk * 1.2, "he slowed to {fastest}");
    assert_eq!(shots, 0, "fired wild");
}

/// A man so loaded that he sprints at under three quarters of a whole run, with a gun wide only past that: the shot
/// he judges is at his own sprint, which leaves it tight, so he runs on and does not slow for it
#[test]
fn a_loaded_man_judges_the_shot_on_the_run_at_his_own_sprint() {
    use super::super::super::Order;
    let (mut sim, mut squad) = armed_room(1, Switches::default());
    let slot = squad.members()[0].slot;
    (sim.modern_handling, sim.bloom_by_speed, sim.bloom_on_sprint, sim.load_pace) = (true, true, true, true);
    let mut w = (*gun_running_at("30")).clone();
    w.gun.as_mut().expect("a gun").moving = [1.9, 1.9, 1.9, 1.9, 3000.0];
    sim.arm(slot, &[(Rc::new(w), 3)]);
    sim.players[slot].armor_load = 1000;
    let sprint = sim.own_paces(slot).sprint;
    assert!(sprint <= 0.75, "not loaded enough: {sprint}");
    sim.npcs.push(terrorist_at([420.0, 0.0, 480.0]));
    sim.players[slot].player.pos = [-450.0, sim.players[slot].player.pos[1], -460.0];
    let point = [450.0, 0.0, -460.0];
    squad.order = Order::Go { point, reached: false };
    let (mut slowest, mut since, mut shots) = (f32::MAX, 0, 0);
    for _ in 0..((8.0 / TICK) as usize) {
        sim.npcs[0].health = crate::combat::Health::new();
        let input = stand(&sim);
        let events = squad.tick(&mut sim, HUMAN, input);
        since = if squad.members()[0].target.is_some() { since + 1 } else { 0 };
        // The first stretch of the way, before the room turns him
        if since > 30 && sim.players[slot].player.pos[0] < -150.0 {
            slowest = slowest.min(sim.players[slot].moved_speed / sim.run_speed());
            shots += events.iter().filter(|e| matches!(e, crate::sim::Event::Shot { player, .. } if *player == slot)).count();
        }
    }
    assert!(shots > 0 && slowest > 0.9 * sprint, "{shots} shots, slowest {slowest} of a sprint of {sprint}");
}
