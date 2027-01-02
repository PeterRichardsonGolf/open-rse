//! When one of ours is hit, mates near him look where it came from: staged in the demo level

use super::super::super::tests::{HUMAN, room, stand, terrorist_at};
use super::super::super::{Order, Squad};
use super::super::{RainbowAi, Switches};
use super::*;
use crate::collision::Player;
use crate::net::bot::{angle_between, sub, yaw_of};
use crate::sim::{Sim, SoundBy, TICK};

type V3 = [f32; 3];

/// How far off the shots come from in the scenes (units)
const FAR: f32 = 1500.0;

/// Two elite members at `a` and `b` (the demo room runs 500 each way from its middle), both held
/// long enough to settle on the way they watch by themselves, and a terrorist under the floor,
/// where no one sees him: the events alone say where his rounds come from
fn pair_at(alert: bool, a: V3, b: V3) -> (Sim, Squad) {
    let (mut sim, mut squad) = room(2);
    let mut npc = terrorist_at([0.0, -5000.0, 0.0]);
    npc.mind.as_mut().unwrap().fire = Some(crate::weapon::Mode::Safety);
    npc.mind.as_mut().unwrap().sight = 1.0;
    sim.npcs = vec![npc];
    // As a game played alone has it
    sim.heard_look = true;
    squad.set_ai(RainbowAi::Elite, 3);
    squad.set_switches(Switches { alert, ..Switches::default() });
    squad.order = Order::Hold;
    tick(&mut sim, &mut squad);
    let slots: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
    sim.players[slots[0]].player = Player::new(a);
    sim.players[slots[1]].player = Player::new(b);
    sim.players[HUMAN].player = Player::new([-400.0, 0.0, 420.0]);
    for _ in 0..(2.0 / TICK) as usize {
        tick(&mut sim, &mut squad);
    }
    for (slot, at) in slots.iter().zip([a, b]) {
        let now = sim.players[*slot].player.pos;
        assert!(crate::sim::squad::flat(now, at) < 60.0, "slot {slot} left his place {at:?} for {now:?}");
    }
    (sim, squad)
}

/// The second man `beside` units along x from the first
fn pair(alert: bool, beside: f32) -> (Sim, Squad) {
    pair_at(alert, [0.0, 0.0, -100.0], [beside, 0.0, -100.0])
}

fn tick(sim: &mut Sim, squad: &mut Squad) {
    let input = stand(sim);
    squad.tick(sim, HUMAN, input);
}

/// A point `FAR` behind the man at `k` as he faces now, at gun height
fn behind(sim: &Sim, squad: &Squad, k: usize) -> V3 {
    let at = sim.players[squad.members()[k].slot].player.pos;
    let way = crate::net::bot::horizontal(squad.elite.as_ref().expect("elite").minds()[k].facing().0);
    [at[0] - way[0] * FAR, 160.0, at[2] - way[2] * FAR]
}

/// The terrorist under the floor put under `from`, where his gun's sound is matched to him
fn gunman_at(sim: &mut Sim, from: V3) {
    sim.npcs[0].pos = [from[0], -5000.0, from[2]];
    sim.npcs[0].floor = -5000.0;
}

/// The events of one round from `from` striking the man at `victim`, with the gun's sound when
/// `heard`
fn struck(sim: &Sim, victim: usize, from: V3, heard: bool) -> Vec<Event> {
    let feet = sim.players[victim].player.pos;
    let mut events = vec![
        Event::OperativeHit { player: victim, zone: 1, from },
        Event::CharacterShot { npc: 0, start: from, end: [feet[0], 120.0, feet[2]] },
    ];
    if heard {
        events.push(Event::Sound { name: "gun.wav".to_string(), at: Some(from), gain: 1.0, by: Some(SoundBy::Npc(0)) });
    }
    events
}

/// How far (degrees) the gun of the man at `k` is off the line to `at`
fn off(sim: &Sim, squad: &Squad, k: usize, at: V3) -> f32 {
    let slot = squad.members()[k].slot;
    let facing = squad.elite.as_ref().expect("elite").minds()[k].facing().0;
    let to = sub(at, sim.players[slot].player.pos);
    angle_between(facing, yaw_of([to[0], 0.0, to[2]])).abs()
}

/// Seconds until the second man faces `at` within 15 degrees, after the first is struck from `from`
fn faces_after(sim: &mut Sim, squad: &mut Squad, from: V3, heard: bool, at: V3, within: f32) -> Option<f32> {
    let victim = squad.members()[0].slot;
    gunman_at(sim, from);
    let events = struck(sim, victim, from, heard);
    squad.elite_after_tick(sim, HUMAN, &events, &Default::default());
    let began = sim.time;
    for _ in 0..(within / TICK) as usize {
        tick(sim, squad);
        if off(sim, squad, 1, at) < 15.0 {
            return Some(sim.time - began);
        }
    }
    None
}

/// Where the man at `k` looks when he looks the way the man at 0 was struck from `from`
fn alongside(sim: &Sim, squad: &Squad, k: usize, from: V3) -> V3 {
    let slots: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
    let (victim, mine) = (sim.players[slots[0]].player.pos, sim.players[slots[k]].player.pos);
    [mine[0] + from[0] - victim[0], 160.0, mine[2] + from[2] - victim[2]]
}

#[test]
fn a_mate_beside_the_man_hit_turns_to_the_shooter() {
    // A shot heard already turns him, and the part does so no slower. A shot no one hears: without
    // the part he does not turn at all.
    for heard in [true, false] {
        let turned = |alert: bool| {
            let (mut sim, mut squad) = pair(alert, 200.0);
            let from = behind(&sim, &squad, 1);
            let at = if heard { from } else { alongside(&sim, &squad, 1, from) };
            assert!(off(&sim, &squad, 1, at) > 120.0, "he starts facing away: {}", off(&sim, &squad, 1, at));
            faces_after(&mut sim, &mut squad, from, heard, at, 1.5)
        };
        let (with, without) = (turned(true), turned(false));
        println!("ALERT beside, heard {heard}: on {with:?}, off {without:?}");
        assert!(with.is_some_and(|t| t <= 0.8), "he did not turn: {with:?}");
        assert!(without.is_none_or(|t| heard && t >= with.unwrap()), "without the part: {without:?}");
    }
}

#[test]
fn the_look_ends_after_two_seconds() {
    let (mut sim, mut squad) = pair(true, 200.0);
    let from = behind(&sim, &squad, 1);
    assert!(faces_after(&mut sim, &mut squad, from, true, from, 1.5).is_some());
    for _ in 0..(3.0 / TICK) as usize {
        tick(&mut sim, &mut squad);
    }
    let m = &squad.elite.as_ref().unwrap().minds[1];
    assert!(m.sense.alert.is_none_or(|a| a.1 <= sim.time), "still looking: {:?} at {}", m.sense.alert, sim.time);
}

#[test]
fn a_man_far_off_is_not_turned() {
    let (mut sim, mut squad) = pair_at(true, [-450.0, 0.0, -450.0], [450.0, 0.0, 420.0]);
    let from = behind(&sim, &squad, 1);
    faces_after(&mut sim, &mut squad, from, false, from, 0.1);
    assert!(squad.elite.as_ref().unwrap().minds[1].sense.alert.is_none(), "turned from over 900 off");
}

#[test]
fn close_by_needs_no_view_and_a_little_further_needs_one() {
    assert!(reached(250.0, false) && reached(300.0, false));
    assert!(!reached(600.0, false) && reached(600.0, true));
    assert!(reached(900.0, true) && !reached(901.0, true));
}

#[test]
fn a_man_with_a_target_is_not_turned_from_it() {
    let (mut sim, mut squad) = pair(true, 200.0);
    let from = behind(&sim, &squad, 1);
    let mine = sim.players[squad.members()[1].slot].player.pos;
    let way = crate::net::bot::horizontal(squad.elite.as_ref().unwrap().minds()[1].facing().0);
    let mut ahead = terrorist_at([mine[0] + way[0] * 250.0, 0.0, mine[2] + way[2] * 250.0]);
    ahead.mind.as_mut().unwrap().fire = Some(crate::weapon::Mode::Safety);
    ahead.mind.as_mut().unwrap().sight = 1.0;
    sim.npcs.push(ahead);
    sim.god = true;
    for _ in 0..(2.0 / TICK) as usize {
        tick(&mut sim, &mut squad);
        if squad.members()[1].target.is_some() {
            break;
        }
    }
    assert!(squad.members()[1].target.is_some(), "he has no target: the scene does not test the rule");
    let victim = squad.members()[0].slot;
    let events = struck(&sim, victim, from, true);
    squad.elite_after_tick(&sim, HUMAN, &events, &Default::default());
    for _ in 0..(0.5 / TICK) as usize {
        tick(&mut sim, &mut squad);
        if squad.members()[1].target.is_some() {
            assert!(off(&sim, &squad, 1, from) > 90.0, "turned from the man he was fighting");
        }
    }
}

#[test]
fn his_legs_go_on_while_he_looks() {
    // The leader walks up the room; the man behind him is struck from where the leader has his back
    let walked = |alert: bool| {
        let (mut sim, mut squad) = pair_at(alert, [0.0, 0.0, -350.0], [0.0, 0.0, -450.0]);
        squad.send_to(&sim, HUMAN, [0.0, 0.0, 420.0]);
        for _ in 0..(0.7 / TICK) as usize {
            tick(&mut sim, &mut squad);
        }
        let slot = squad.members()[0].slot;
        let before = sim.players[slot].player.pos;
        let victim = squad.members()[1].slot;
        let from = behind(&sim, &squad, 0);
        let events = struck(&sim, victim, from, true);
        squad.elite_after_tick(&sim, HUMAN, &events, &Default::default());
        let mut looked = false;
        for _ in 0..(1.2 / TICK) as usize {
            tick(&mut sim, &mut squad);
            looked |= off(&sim, &squad, 0, from) < 30.0;
        }
        let after = sim.players[slot].player.pos;
        (crate::sim::squad::flat(before, after), looked)
    };
    let (on, looked) = walked(true);
    let (without, looked_without) = walked(false);
    println!("ALERT legs: on {on:.0}, off {without:.0}, looked {looked}, without the part {looked_without}");
    assert!(without > 100.0, "he was not walking: {without}");
    assert!(on >= 0.6 * without, "his legs stopped: {on:.0} against {without:.0}");
    assert!(looked, "he never looked back");
}

#[test]
fn a_hit_by_one_of_ours_turns_no_one() {
    let (mut sim, mut squad) = pair(true, 200.0);
    let victim = squad.members()[0].slot;
    let from = behind(&sim, &squad, 1);
    let events = vec![Event::OperativeHit { player: victim, zone: 1, from }, Event::Shot { player: HUMAN, start: from, end: from, hit_character: true, burst: 0 }];
    squad.elite_after_tick(&sim, HUMAN, &events, &Default::default());
    assert!(squad.elite.as_ref().unwrap().minds[1].sense.alert.is_none());
    tick(&mut sim, &mut squad);
}

#[test]
fn a_man_answering_a_shooter_is_not_turned_from_him() {
    let (mut sim, mut squad) = pair(true, 200.0);
    sim.god = true;
    // Rounds past him from ahead, which he answers
    let mine = sim.players[squad.members()[1].slot].player.pos;
    let way = crate::net::bot::horizontal(squad.elite.as_ref().unwrap().minds()[1].facing().0);
    let ahead: V3 = [mine[0] + way[0] * 900.0, 160.0, mine[2] + way[2] * 900.0];
    gunman_at(&mut sim, ahead);
    let past = vec![
        Event::CharacterShot { npc: 0, start: ahead, end: [mine[0] + 40.0, 120.0, mine[2]] },
        Event::Sound { name: "gun.wav".to_string(), at: Some(ahead), gain: 1.0, by: Some(SoundBy::Npc(0)) },
    ];
    squad.elite_after_tick(&sim, HUMAN, &past, &Default::default());
    for _ in 0..(1.0 / TICK) as usize {
        tick(&mut sim, &mut squad);
    }
    let answering = squad.elite.as_ref().unwrap().minds[1].shooter.origin();
    assert!(answering.is_some(), "he answers no one: the scene does not test the rule");
    let victim = squad.members()[0].slot;
    let behind = behind(&sim, &squad, 1);
    gunman_at(&mut sim, behind);
    let events = struck(&sim, victim, behind, true);
    squad.elite_after_tick(&sim, HUMAN, &events, &Default::default());
    for _ in 0..(0.8 / TICK) as usize {
        tick(&mut sim, &mut squad);
        if squad.elite.as_ref().unwrap().minds[1].shooter.origin() == answering {
            assert!(off(&sim, &squad, 1, ahead) < 60.0, "turned from the man he was answering: {}", off(&sim, &squad, 1, ahead));
        }
    }
}

#[test]
fn a_look_aside_does_not_take_him_off_his_way() {
    // The leader walks straight up the room; struck man behind him, the shot from his side or from
    // behind him: how far off the straight line he gets, and how far up it
    let walked = |alert: bool, side: f32, back: f32| {
        let (mut sim, mut squad) = pair_at(alert, [0.0, 0.0, -350.0], [0.0, 0.0, -450.0]);
        squad.send_to(&sim, HUMAN, [0.0, 0.0, 420.0]);
        for _ in 0..(0.7 / TICK) as usize {
            tick(&mut sim, &mut squad);
        }
        let slot = squad.members()[0].slot;
        let began = sim.players[slot].player.pos;
        let victim = squad.members()[1].slot;
        let from = [began[0] + side, 160.0, began[2] - back];
        gunman_at(&mut sim, from);
        let events = struck(&sim, victim, from, true);
        squad.elite_after_tick(&sim, HUMAN, &events, &Default::default());
        let mut off_line = 0.0f32;
        for _ in 0..(1.2 / TICK) as usize {
            tick(&mut sim, &mut squad);
            off_line = off_line.max((sim.players[slot].player.pos[0] - began[0]).abs());
        }
        (off_line, sim.players[slot].player.pos[2] - began[2])
    };
    for (side, back) in [(1500.0, 0.0), (0.0, 1500.0), (1500.0, 600.0)] {
        let (on, without) = (walked(true, side, back), walked(false, side, back));
        println!("ALERT way, shot from {side} {back}: off line {:.0} against {:.0}, up {:.0} against {:.0}", on.0, without.0, on.1, without.1);
        // Within a body's half-width of where he would have been: while he turns, his eight keys
        // hold the line only roughly
        assert!(on.0 <= without.0 + crate::sim::HIT_RADIUS, "the look took him off his way: {on:?} against {without:?}");
    }
}

#[test]
fn the_shots_of_a_tick_are_matched_to_their_sounds_once_for_all_teams() {
    let (mut sim, mut squad) = pair(true, 200.0);
    let from = behind(&sim, &squad, 1);
    gunman_at(&mut sim, from);
    let events = struck(&sim, squad.members()[0].slot, from, true);
    let shots = std::cell::OnceCell::new();
    crate::sim::squad::elite::teamwork::alert(&mut squad, &sim, HUMAN, &events, &shots);
    assert_eq!(shots.get().map(|s| s.len()), Some(1), "the match was not kept for the next team");
}

/// A terrorist standing at `from`, whose shot strikes the second man, far from the first
fn shot_from(sim: &mut Sim, squad: &mut Squad, from: V3) {
    (sim.npcs[0].pos, sim.npcs[0].floor) = ([from[0], 0.0, from[2]], 0.0);
    // The demo room has no sound table: his gun carries across it
    sim.reaches.insert("gun.wav".to_string(), 1500.0);
    let victim = squad.members()[1].slot;
    let events = struck(sim, victim, from, true);
    squad.elite_after_tick(sim, HUMAN, &events, &Default::default());
}

#[test]
fn a_mate_who_hears_the_shot_turns_however_far_the_man_hit() {
    let turned = |rearwatch: bool| {
        let (mut sim, mut squad) = pair_at(true, [450.0, 0.0, 420.0], [-450.0, 0.0, -450.0]);
        squad.set_switches(Switches { rearwatch, ..Switches::default() });
        shot_from(&mut sim, &mut squad, [0.0, 160.0, 0.0]);
        squad.elite.as_ref().unwrap().minds[0].sense.alert.is_some()
    };
    assert!(turned(true));
    assert!(!turned(false));
}

#[test]
fn a_mate_on_his_way_fires_at_the_man_behind_him_once_he_sees_him() {
    let fired = || {
        let (mut sim, mut squad) = pair_at(true, [50.0, 0.0, 420.0], [-450.0, 0.0, -450.0]);
        sim.god = true;
        // The first man goes on across the room, the second comes after him
        squad.send_to(&sim, HUMAN, [-480.0, 0.0, 420.0]);
        for _ in 0..(0.2 / TICK) as usize {
            tick(&mut sim, &mut squad);
        }
        let slot = squad.members()[0].slot;
        let rounds = sim.players[slot].ammo;
        shot_from(&mut sim, &mut squad, [450.0, 160.0, 420.0]);
        for _ in 0..(1.0 / TICK) as usize {
            tick(&mut sim, &mut squad);
            if sim.players[slot].ammo < rounds {
                return true;
            }
        }
        false
    };
    assert!(fired(), "never fired at the man behind him");
}

// A team with the original's AI plays tick for tick as it did, whatever the Elite's parts are set to
#[test]
fn a_team_with_the_originals_ai_is_as_it_was_with_the_new_parts_on_and_off() {
    let played = |switches: Switches| {
        let (mut sim, mut squad) = room(2);
        let mut npc = terrorist_at([300.0, 0.0, 300.0]);
        npc.mind.as_mut().unwrap().sight = 1.0;
        sim.npcs = vec![npc];
        squad.set_switches(switches);
        squad.hold_for_players();
        let mut sums = Vec::new();
        for _ in 0..(5.0 / TICK) as usize {
            tick(&mut sim, &mut squad);
            sums.push(sim.checksum());
        }
        sums
    };
    assert_eq!(played(Switches::default()), played(Switches { rearwatch: false, holdstart: false, ..Switches::default() }));
}

// A man who holds a doorway keeps to it: a shot heard from far off does not turn him
#[test]
fn a_mate_who_holds_a_doorway_is_not_turned_by_a_shot_he_only_hears() {
    let turned = |holds: bool| {
        let (mut sim, mut squad) = pair_at(true, [450.0, 0.0, 420.0], [-450.0, 0.0, -450.0]);
        if holds {
            let slot = squad.members()[0].slot;
            squad.team.hold_for_test(vec![crate::sim::squad::team::Spot { slot, at: [450.0, 0.0, 420.0], face: [450.0, 0.0, 600.0], pitch: false }]);
        }
        shot_from(&mut sim, &mut squad, [0.0, 160.0, 0.0]);
        squad.elite.as_ref().unwrap().minds[0].sense.alert.is_some()
    };
    assert!(turned(false), "the scene does not test the part");
    assert!(!turned(true));
}
