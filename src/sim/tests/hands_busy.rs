//! A busy man (`Sim::hands_busy`): what a throw, a reload or a change keeps him from, and what a ladder, a climb,
//! work, a landing or the air keep him from beginning.

use super::*;
use super::tests::{at_a_ladder, at_a_ledge, demo, demo_door};

fn holding() -> Input {
    Input { run: true, ..Input::default() }
}

fn using() -> Input {
    Input { use_key: true, ..holding() }
}

fn step(sim: &mut Sim, input: Input, seconds: f32) {
    for _ in 0..(seconds / TICK).round() as usize {
        sim.tick(&[input], TICK);
    }
}

/// Starts a reload by the key, with a magazine short of full
fn reload(sim: &mut Sim) {
    sim.players[0].ammo = 10;
    sim.tick(&[Input { reload: true, ..holding() }], TICK);
    assert!(sim.players[0].reload_until.is_some(), "no reload");
}

#[test]
fn a_reload_refuses_the_ledge_and_a_key_kept_down_takes_it_as_soon_as_he_is_free() {
    for rule in [false, true] {
        let mut sim = at_a_ledge();
        sim.hands_busy = rule;
        reload(&mut sim);
        step(&mut sim, using(), 0.2);
        assert_eq!(sim.players[0].climbing.is_some(), !rule, "rule {rule}");
        if !rule {
            continue;
        }
        // The refusal touches nothing of the reload
        let until = sim.players[0].reload_until.unwrap();
        while sim.players[0].reload_until.is_some() {
            assert!(sim.players[0].climbing.is_none() && sim.players[0].reload_until == Some(until));
            sim.tick(&[using()], TICK);
        }
        sim.tick(&[using()], TICK);
        assert!(sim.players[0].climbing.is_some(), "not taken once free");
        assert_eq!(sim.players[0].ammo, 30);
    }
}

#[test]
fn a_press_let_go_while_he_is_busy_is_lost() {
    let mut sim = at_a_ledge();
    sim.hands_busy = true;
    reload(&mut sim);
    step(&mut sim, using(), 0.2);
    step(&mut sim, holding(), 5.0);
    assert!(sim.players[0].reload_until.is_none() && sim.players[0].climbing.is_none());
}

#[test]
fn a_ladder_waits_out_the_wind_up_the_throw_and_the_draw_after_it() {
    let mut sim = at_a_ladder();
    sim.hands_busy = true;
    sim.tick(&[Input { grenade: true, ..holding() }], TICK);
    step(&mut sim, holding(), 1.5);
    let grenades = sim.players[0].grenades_left;
    let wind = Input { fire: true, ..holding() };
    step(&mut sim, wind, 0.3);
    assert!(sim.players[0].charge_from.is_some(), "no wind-up");
    step(&mut sim, Input { use_key: true, ..wind }, 0.5);
    assert!(sim.players[0].ladder.is_none() && sim.players[0].charge_from.is_some(), "the wind-up gave way to the ladder");
    // Let go of the trigger with the use key down: the throw goes, then the ladder
    let mut free = false;
    for _ in 0..(6.0 / TICK) as usize {
        sim.tick(&[using()], TICK);
        let p = &sim.players[0];
        if p.ladder.is_some() {
            assert!(free, "the ladder was taken with his hands still busy");
            break;
        }
        free = p.throw.is_none() && p.charge_from.is_none() && p.arms.draw_until <= sim.time;
    }
    assert!(sim.players[0].ladder.is_some(), "never taken");
    assert_eq!(sim.players[0].grenades_left, grenades - 1);
}

#[test]
fn one_long_press_works_a_door_once() {
    let mut sim = demo();
    (sim.hands_busy, sim.locked_doors) = (true, true);
    sim.doors.push(demo_door([0.0, 0.0, -200.0]));
    sim.door_states.push(crate::door::DoorState::default());
    let (eye, at) = (sim.eye(0), sim.doors[0].center(0.0));
    let d = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]];
    let yaw = quantize((-d[0]).atan2(d[2]).to_degrees());
    let pitch = quantize((d[1] / d.iter().map(|v| v * v).sum::<f32>().sqrt()).asin().to_degrees());
    let stand = Input { yaw, pitch, ..holding() };
    sim.players[0].ammo = 10;
    sim.tick(&[Input { reload: true, ..stand }], TICK);
    step(&mut sim, Input { use_key: true, ..stand }, 0.2);
    assert!(!sim.door_states[0].opening, "a door worked during a reload");
    step(&mut sim, Input { use_key: true, ..stand }, RELOAD_SECONDS);
    assert!(sim.door_states[0].opening, "the key kept down did not work it");
    step(&mut sim, Input { use_key: true, ..stand }, 4.0);
    assert!(sim.door_states[0].opening && sim.door_states[0].open == 1.0, "worked twice: {:?}", sim.door_states[0]);
}

/// Whether a reload, the gun key and the grenade key each still do their work, with the man as `held` leaves him
fn begins(rule: bool, mut sim: Sim, held: &dyn Fn(&mut Sim)) -> (bool, bool) {
    sim.hands_busy = rule;
    sim.players[0].ammo = 10;
    held(&mut sim);
    sim.tick(&[Input { reload: true, ..holding() }], TICK);
    let reloads = sim.players[0].reload_until.is_some();
    sim.players[0].reload_until = None;
    held(&mut sim);
    sim.tick(&[Input { grenade: true, ..holding() }], TICK);
    (reloads, sim.players[0].equipped_grenade)
}

#[test]
fn on_a_ladder_at_work_or_falling_he_begins_no_reload_and_takes_nothing_else_out() {
    let ladder = |sim: &mut Sim| {
        if sim.players[0].ladder.is_none() {
            super::tests::press_use(sim, 0);
        }
        assert!(sim.players[0].ladder.is_some());
    };
    let work = |sim: &mut Sim| sim.players[0].use_holding = true;
    let air = |sim: &mut Sim| {
        let at = sim.players[0].player.pos;
        sim.players[0].plunge.air = Some(airfall::Air { vel: [0.0; 3], since: sim.time, from: at });
    };
    let landing = |sim: &mut Sim| sim.players[0].plunge.landed = Some((sim.time, sim.time + 1.0));
    for (what, held) in [("ladder", &ladder as &dyn Fn(&mut Sim)), ("work", &work), ("air", &air), ("landing", &landing)] {
        assert_eq!(begins(true, at_a_ladder(), held), (false, false), "{what}");
    }
    assert_eq!(begins(false, at_a_ladder(), &work), (true, true), "without the rule");
}

#[test]
fn a_landing_breaks_a_reload_with_no_rounds_and_the_gun_is_drawn_again() {
    let mut sim = demo();
    sim.hands_busy = true;
    sim.tick(&[holding()], TICK);
    reload(&mut sim);
    let (at, reserve) = (sim.players[0].player.pos, sim.players[0].reserve);
    sim.land(Actor::Player(0), 0.0, at, at, &mut Vec::new());
    let p = &sim.players[0];
    assert_eq!((p.reload_until, p.ammo, p.reserve), (None, 10, reserve));
    assert!(p.arms.draw_until > sim.time, "not drawn again");
    step(&mut sim, holding(), 5.0);
    assert_eq!((sim.players[0].ammo, sim.players[0].reserve), (10, reserve), "rounds given after all");
    reload(&mut sim);
}

#[test]
fn a_busy_character_opens_no_door_and_a_landing_puts_his_reload_back() {
    for rule in [false, true] {
        let mut sim = demo();
        sim.hands_busy = rule;
        sim.doors.push(demo_door([0.0, 0.0, -200.0]));
        sim.door_states.push(crate::door::DoorState::default());
        let mut mind = terrorist::tests::going(characters::Gait::Walk);
        sim.time = 5.0;
        // A reload a second in
        mind.time_reload(None, 1.0, sim.time - 1.0, 3.0);
        sim.npcs.push(Npc { pos: [0.0, 0.0, -250.0], floor: 0.0, mind: Some(mind), terrorist: true, ..Npc::default() });
        sim.npc_open(0, 0, &mut Vec::new());
        assert_eq!(sim.door_states[0].opening, !rule, "rule {rule}");
        let until = sim.npcs[0].mind.as_ref().unwrap().reload_until.unwrap();
        let at = sim.npcs[0].pos;
        sim.land(Actor::Npc(0), 0.0, at, at, &mut Vec::new());
        let after = sim.npcs[0].mind.as_ref().unwrap().reload_until.unwrap();
        assert_eq!(after > until, rule, "rule {rule}: {until} {after}");
    }
}

#[test]
fn every_landing_ends_in_a_draw_of_what_he_holds_and_a_step_down_does_not() {
    for (rule, modern) in [(false, false), (true, false), (true, true)] {
        let mut sim = demo();
        (sim.hands_busy, sim.modern_handling) = (rule, modern);
        step(&mut sim, holding(), 1.0);
        let at = sim.players[0].player.pos;
        assert!(sim.players[0].reload_until.is_none() && sim.players[0].arms.draw_until <= sim.time);
        sim.land(Actor::Player(0), 0.0, at, at, &mut Vec::new());
        assert_eq!(sim.players[0].arms.draw_until > sim.time, rule, "rule {rule} modern {modern}");
        if rule {
            assert!(sim.players[0].next_shot > sim.time, "he may fire in the draw");
        }
    }
    // A drop too small to be in the air for plays no landing motion
    let mut sim = demo();
    sim.hands_busy = true;
    step(&mut sim, holding(), 1.0);
    sim.players[0].player.pos[1] += FALL_AIRBORNE * 0.5;
    for _ in 0..(1.0 / TICK) as usize {
        sim.tick(&[holding()], TICK);
        assert!(sim.players[0].plunge.air.is_none() && sim.players[0].arms.draw_until <= sim.time);
    }
}

#[test]
fn a_characters_shell_poses_his_arms_alone_only_under_the_rule() {
    for rule in [false, true] {
        let mut sim = demo();
        (sim.hands_busy, sim.reload_rules, sim.modern_handling) = (rule, true, false);
        let mut mind = terrorist::tests::going(characters::Gait::Walk);
        mind.shotgun = true;
        sim.time = 5.0;
        mind.time_reload(None, 1.0, sim.time, 3.0);
        sim.npcs.push(Npc { pos: [0.0, 0.0, -250.0], floor: 0.0, mind: Some(mind), terrorist: true, ..Npc::default() });
        step(&mut sim, holding(), 0.1);
        assert_eq!((sim.npcs[0].reload.is_some(), sim.npcs[0].reload_shell), (true, rule), "rule {rule}");
    }
}
