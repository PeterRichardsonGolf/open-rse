use super::super::{RainbowAi, Switches};
use super::*;
use crate::collision::Player;
use crate::mission::Alertness;
use crate::net::bot::{angle_between, sub, yaw_of};
use crate::sim::aim::MP5K;
use crate::sim::characters::Npc;
use crate::sim::squad::Command;
use crate::sim::squad::tests::{HUMAN, level, room, stand, terrorist_at, walk_to};
use crate::sim::terrorist::Mind;
use crate::sim::{Input, Sim};
use crate::util::unit3;
use std::rc::Rc;

/// Where the unseen shooter's shots leave his gun: across the demo room from the members
const ORIGIN: V3 = [100.0, 150.0, 420.0];

/// A gun with every fire mode, as the MP5's file has it
fn gun() -> Rc<crate::weapon::Weapon> {
    let text = "ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n";
    Rc::new(crate::weapon::parse(text).unwrap())
}

/// A terrorist that sees nothing and so never fires, standing at `at`
fn silent_at(at: V3) -> Npc {
    let mut n = terrorist_at(at);
    n.mind = Some(Mind::new(Alertness::Bored, 0.4, 0.3, 0.0, MP5K, 30, 3));
    n
}

/// The demo room with `count` armed elite members standing 200 apart at its near end, the parts
/// `switches` on, the player in the corner behind them looking away from the far end, and the only
/// terrorist far outside the room, where no one can see him. The members' slots.
fn scene(count: usize, switches: Switches) -> (Sim, Squad, Vec<usize>) {
    let (mut sim, mut squad) = room(count);
    sim.arm(HUMAN, &[(gun(), 3)]);
    let slots: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
    for (i, &slot) in slots.iter().enumerate() {
        sim.arm(slot, &[(gun(), 3)]);
        sim.players[slot].player = Player { on_ground: true, ..Player::new([200.0 * i as f32, 0.0, -300.0]) };
    }
    sim.players[HUMAN].player = Player { on_ground: true, ..Player::new([-420.0, 0.0, -420.0]) };
    let mut away = Input::default();
    away.set_look(yaw_of([0.0, 0.0, -1.0]), 0.0);
    sim.players[HUMAN].look = (away.yaw, away.pitch);
    sim.npcs = vec![silent_at([0.0, 0.0, 6000.0])];
    // The sound `fire_from` gives a shot, carried across the room and well past it
    sim.reaches.insert("gun.wav".to_string(), 5000.0);
    squad.set_ai(RainbowAi::Elite, 3);
    squad.set_switches(switches);
    (sim, squad, slots)
}

/// A shot of the unseen terrorist's from `ORIGIN` that passes the head of each of `at` and goes on
/// past him, given to the squad as the game's tick would give it
fn volley(sim: &Sim, squad: &mut Squad, at: &[usize]) {
    volley_from(sim, squad, ORIGIN, at);
}

/// `volley` with the gun at `from`
fn volley_from(sim: &Sim, squad: &mut Squad, from: V3, at: &[usize]) {
    let events: Vec<Event> = at
        .iter()
        .map(|&slot| {
            let eye = sim.eye(slot);
            let on = unit3(sub(eye, from));
            Event::CharacterShot { npc: 0, start: from, end: [eye[0] + on[0] * 300.0, eye[1] + on[1] * 300.0, eye[2] + on[2] * 300.0] }
        })
        .collect();
    squad.elite_after_tick(sim, HUMAN, &events, &Default::default());
}

/// Runs `seconds` with the player standing; every `every` seconds (from the start) the unseen
/// terrorist fires a volley at `at`. Each tick's shots by the members: (time, slot, start, end).
fn play(sim: &mut Sim, squad: &mut Squad, seconds: f32, every: Option<f32>, at: &[usize], each: impl FnMut(&Sim, &Squad)) -> Vec<(f32, usize, V3, V3)> {
    play_as(sim, squad, seconds, every, at, stand, each)
}

/// `play` with the player doing what `who` says
fn play_as(sim: &mut Sim, squad: &mut Squad, seconds: f32, every: Option<f32>, at: &[usize], who: impl Fn(&Sim) -> Input, mut each: impl FnMut(&Sim, &Squad)) -> Vec<(f32, usize, V3, V3)> {
    let start = sim.time;
    let mut next = start;
    let mut shots = Vec::new();
    for _ in 0..(seconds / crate::sim::TICK).round() as usize {
        let input = who(sim);
        for e in squad.tick(sim, HUMAN, input) {
            if let Event::Shot { player, start, end, .. } = e {
                shots.push((sim.time, player, start, end));
            }
        }
        if every.is_some_and(|_| sim.time >= next) {
            volley(sim, squad, at);
            next += every.unwrap_or(f32::MAX);
        }
        each(sim, squad);
    }
    shots
}

/// How far member `k` faces from `at`, degrees
fn off(sim: &Sim, squad: &Squad, k: usize, at: V3) -> f32 {
    let slot = squad.members()[k].slot;
    angle_between(squad.elite.as_ref().expect("elite").minds[k].gunner.facing().0, yaw_of(sub(at, sim.eye(slot)))).abs()
}

fn on() -> Switches {
    Switches::default()
}

fn off_switch() -> Switches {
    Switches { shooter: false, ..Switches::default() }
}

#[test]
fn a_member_shot_at_by_one_he_cannot_see_keeps_looking_where_the_shots_come_from() {
    for switches in [on(), off_switch()] {
        let (mut sim, mut squad, slots) = scene(1, switches);
        play(&mut sim, &mut squad, 0.2, None, &[], |_, _| {});
        volley(&sim, &mut squad, &slots);
        // Past the 2 s of a look at a heard shot, and the reaction's turn, while the player walks
        // off along the room, across the way to the shots
        let mut offs = Vec::new();
        let walk = |sim: &Sim| walk_to(sim, [400.0, 0.0, -420.0]);
        play_as(&mut sim, &mut squad, 3.0, None, &[], walk, |sim, squad| offs.push(off(sim, squad, 0, ORIGIN)));
        // The widest he looked away from it once turned to it (past the first half second)
        let widest = offs[(0.5 / crate::sim::TICK) as usize..].iter().copied().fold(0.0, f32::max);
        println!("shooter {}: off the shots' place every 0.25 s {:?}, at the widest {widest:.0}", switches.shooter, offs.iter().step_by(15).map(|o| o.round()).collect::<Vec<_>>());
        if switches.shooter {
            assert!(widest < 15.0, "he looked away from where the shots came from: {widest}");
            assert_eq!(squad.elite.as_ref().unwrap().minds[0].shooter.origin(), Some(ORIGIN));
            // Telemetry: it began, and after a quiet `ORIGIN_HOLD` it ends
            play(&mut sim, &mut squad, ORIGIN_HOLD - 2.5, None, &[], |_, _| {});
            assert_eq!(squad.elite.as_ref().unwrap().minds[0].shooter.origin(), None);
            let lines: Vec<&str> = squad.events.iter().filter_map(|e| match e {
                AiEvent::Behaviour { slot, what, .. } if *slot == slots[0] => Some(*what),
                _ => None,
            }).collect();
            assert!(lines.windows(2).any(|w| w[0] == "shooter" && w[1] != "shooter"), "{lines:?}");
        } else {
            assert!(widest > 45.0, "with the part off he still looks there: {widest}");
        }
    }
}

#[test]
fn he_crouches_and_then_one_member_closes_to_see() {
    for switches in [on(), off_switch()] {
        let (mut sim, mut squad, slots) = scene(2, switches);
        // A team under its own first man: behind a player on follow no one closes
        sim.players[HUMAN].active = false;
        let before: Vec<f32> = slots.iter().map(|&s| flat(sim.players[s].player.pos, ORIGIN)).collect();
        let mut crouched_at = [None, None];
        play(&mut sim, &mut squad, 7.0, Some(1.0), &slots, |sim, _| {
            for (i, &s) in slots.iter().enumerate() {
                if crouched_at[i].is_none() && sim.players[s].player.crouched {
                    crouched_at[i] = Some(sim.time);
                }
            }
        });
        let came: Vec<f32> = slots.iter().zip(&before).map(|(&s, b)| b - flat(sim.players[s].player.pos, ORIGIN)).collect();
        println!("shooter {}: crouched at {crouched_at:?}, came nearer by {came:?}", switches.shooter);
        if switches.shooter {
            assert!(crouched_at.iter().all(|c| c.is_some_and(|t| t < 1.0)), "{crouched_at:?}");
            // The nearer closes (the two are alike far: the tie goes to the first by slot)
            let nearest = if before[0] <= before[1] { 0 } else { 1 };
            assert!(came[nearest] > 150.0, "the nearest never closed: {came:?}");
            assert!(came[1 - nearest].abs() < 40.0, "the other moved: {came:?}");
        } else {
            assert!(came.iter().all(|c| *c < 150.0), "{came:?}");
        }
    }
}

#[test]
fn under_a_hold_order_nobody_moves_toward_the_shooter() {
    let (mut sim, mut squad, slots) = scene(2, on());
    assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Team holds");
    let before: Vec<V3> = slots.iter().map(|&s| sim.players[s].player.pos).collect();
    play(&mut sim, &mut squad, 5.0, Some(1.0), &slots, |_, _| {});
    for (&s, b) in slots.iter().zip(&before) {
        assert!(flat(sim.players[s].player.pos, *b) < 40.0, "{s} moved from {b:?} to {:?}", sim.players[s].player.pos);
        assert!(sim.players[s].player.crouched, "{s} is not crouched");
    }
}

/// How far (degrees) a shot from `start` to `end` went from the line to `at`
fn off_line(start: V3, end: V3, at: V3) -> f32 {
    let (a, b) = (unit3(sub(end, start)), unit3(sub(at, start)));
    (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0).acos().to_degrees()
}

#[test]
fn he_fires_short_bursts_where_the_shots_come_from() {
    for switches in [on(), off_switch()] {
        let (mut sim, mut squad, slots) = scene(1, switches);
        assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Team holds");
        let mut modes = Vec::new();
        let shots = play(&mut sim, &mut squad, 4.0, Some(1.0), &slots, |sim, _| modes.push(sim.players[slots[0]].arms.mode()));
        let mine: Vec<&(f32, usize, V3, V3)> = shots.iter().filter(|s| s.1 == slots[0]).collect();
        println!("shooter {}: {} shots at {:?}", switches.shooter, mine.len(), mine.iter().map(|s| s.0).collect::<Vec<_>>());
        if !switches.shooter {
            assert!(mine.is_empty(), "with the part off he fired at no one he saw");
            continue;
        }
        assert!(mine.len() >= 2 * BURST_ROUNDS as usize, "{} shots", mine.len());
        let worst = mine.iter().map(|s| off_line(s.2, s.3, ORIGIN)).fold(0.0, f32::max);
        println!("the widest shot is {worst:.1} degrees off the line to the shots' place");
        // The gun idles in auto, as the brain wants it, so the first rounds go with its wider spread
        assert!(worst < 12.0, "a shot went elsewhere: {worst}");
        // In bursts, with a rest between, and in the suppressing mode (auto, which the gun has)
        let at: Vec<f32> = mine.iter().map(|s| s.0).collect();
        assert!(at.windows(2).any(|w| w[1] - w[0] > 0.8 * SUPPRESS_REST), "no rest: {at:?}");
        assert!(modes.contains(&Some(Mode::Auto)), "{modes:?}");
    }
}

#[test]
fn he_never_fires_toward_the_shooter_through_a_teammate() {
    // The old rule, with the `friends` part left out (with it on he fires through a friend)
    let (mut sim, mut squad, slots) = scene(1, Switches { friends: false, ..on() });
    assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Team holds");
    // The player stands on the line between him and the shots' place
    let feet = sim.players[slots[0]].player.pos;
    sim.players[HUMAN].player = Player { on_ground: true, ..Player::new([(feet[0] + ORIGIN[0]) / 2.0, 0.0, (feet[2] + ORIGIN[2]) / 2.0]) };
    let shots = play(&mut sim, &mut squad, 4.0, Some(1.0), &slots, |_, _| {});
    assert!(shots.iter().all(|s| s.1 != slots[0]), "he fired past the player");
    assert_eq!(squad.elite.as_ref().unwrap().minds[0].shooter.origin(), Some(ORIGIN), "he still keeps the place");
}

#[test]
fn a_seen_target_still_gets_the_drill_after_suppression_ends() {
    let (mut sim, mut squad, slots) = scene(1, on());
    let slot = slots[0];
    assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Team holds");
    let shots = play(&mut sim, &mut squad, 3.0, Some(0.5), &slots, |_, _| {});
    assert!(shots.iter().any(|s| s.1 == slot), "he never suppressed");
    // Now the shooter steps out where his shots came from, in full view, and stays up
    let feet = [ORIGIN[0], 0.0, ORIGIN[2]];
    sim.npcs[0] = silent_at(feet);
    let h = sim.world.params().body_height(false);
    let (head, chest) = ([feet[0], 0.94 * h, feet[2]], [feet[0], 0.65 * h, feet[2]]);
    let mut drill = Vec::new();
    let mut ended = None;
    for _ in 0..(4.0 / crate::sim::TICK) as usize {
        let input = stand(&sim);
        for e in squad.tick(&mut sim, HUMAN, input) {
            if let Event::Shot { player, start, end, .. } = e {
                if player == slot && squad.members()[0].target.is_some() {
                    let to = |p: V3| {
                        let d = unit3(sub(end, start));
                        let q = sub(p, start);
                        let along = q[0] * d[0] + q[1] * d[1] + q[2] * d[2];
                        crate::util::dist3(p, [start[0] + d[0] * along, start[1] + d[1] * along, start[2] + d[2] * along])
                    };
                    drill.push(if to(head) < to(chest) { "head" } else { "chest" });
                    assert_eq!(sim.players[slot].arms.mode(), Some(Mode::Single), "the drill is in single shots");
                }
            }
        }
        if ended.is_none() && squad.elite.as_ref().unwrap().minds[0].shooter.origin().is_none() {
            ended = Some(sim.time);
        }
        // He stays up through the drill
        sim.npcs[0].health = crate::combat::Health::new();
    }
    println!("drill after the suppression (ended {ended:?}): {drill:?}");
    assert!(ended.is_some(), "the answer never ended on seeing him");
    assert!(drill.len() >= 3, "{drill:?}");
    assert_eq!(&drill[..3], &["chest", "chest", "head"]);
}

// ---- BT02: a searching team under fire from a shooter it does not see

/// Where a shotgunner kneeling at a window of BT02's upper floor (room 301) fired from, about 32 m
/// from the garden below, and where three of a searching team crouched under his fire
const BT02_MUZZLE: V3 = [33857.0, 33224.0, 34559.0];
const BT02_TEAM: [V3; 3] = [[35752.0, 32765.0, 31919.0], [35762.0, 32765.0, 31787.0], [35738.0, 32764.0, 31655.0]];

/// What a searching elite team did in `seconds` of shots from `BT02_MUZZLE` at its members, one
/// volley every second, with `contact_return_fire` as `answer`: the rounds its members fired toward
/// the shots' place, whether the search still had it on the way somewhere at the first volley, and
/// how far (units) the first member went in that time. The shooter kneels there and sees no one, so
/// only the volleys tell the team of him. None without the game's data.
fn bt02_searching_team_under_fire(answer: bool, seconds: f32) -> Option<(usize, bool, f32)> {
    let (mut sim, _) = level("bt02")?;
    // As a card's `terrorists none`: the mission's rules go with its terrorists
    sim.rules = None;
    // The shooter must stay unseen: the mission's own longer sight would let the team see him from
    // where he kneels, so the team's own reach stands in
    sim.sight = crate::sim::squad::SIGHT;
    sim.team_search = true;
    sim.rooms_fully_seen = true;
    sim.contact_return_fire = answer;
    let floor = sim.world.ground_at(BT02_MUZZLE[0], BT02_MUZZLE[2], BT02_MUZZLE[1]).expect("the floor at the window");
    let mut shooter = silent_at([BT02_MUZZLE[0], floor, BT02_MUZZLE[2]]);
    shooter.stance = Some(crate::mission::Stance::Kneel);
    sim.npcs = vec![shooter];
    let nav = crate::sim::squad::Navigation::for_squad_from(&sim, "data/map/bt02/bt02.map", &[BT02_TEAM[0]]);
    let mut squad = Squad::new(Some(nav));
    let slots = squad.enlist_at(&mut sim, HUMAN, &BT02_TEAM, 3);
    assert_eq!(slots.len(), 3);
    for &slot in &slots {
        sim.arm(slot, &[(gun(), 3)]);
    }
    squad.set_ai(RainbowAi::Elite, 5);
    squad.set_plan(0, &[], true);
    assert_eq!(squad.command(&mut sim, HUMAN, Command::TeamSearch), "Search");
    // The search picks a sector and sends the team on its way
    for _ in 0..(1.0 / crate::sim::TICK).round() as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
    }
    let sent = matches!(squad.order, Order::Go { reached: false, .. });
    let from = sim.players[slots[0]].player.pos;
    let volley = |sim: &Sim, squad: &mut Squad| {
        let events: Vec<Event> = slots
            .iter()
            .filter(|&&s| alive(sim, s))
            .map(|&slot| {
                let eye = sim.eye(slot);
                let on = unit3(sub(eye, BT02_MUZZLE));
                Event::CharacterShot { npc: 0, start: BT02_MUZZLE, end: [eye[0] + on[0] * 300.0, eye[1] + on[1] * 300.0, eye[2] + on[2] * 300.0] }
            })
            .collect();
        squad.elite_after_tick(sim, HUMAN, &events, &Default::default());
    };
    let (start, mut next, mut back) = (sim.time, sim.time, 0);
    while sim.time - start < seconds {
        if sim.time >= next {
            volley(&sim, &mut squad);
            next += 1.0;
        }
        let input = stand(&sim);
        for e in squad.tick(&mut sim, HUMAN, input) {
            if let Event::Shot { player, start, end, .. } = e {
                if slots.contains(&player) && off_line(start, end, BT02_MUZZLE) < 8.0 {
                    back += 1;
                }
            }
        }
    }
    let went = flat(sim.players[slots[0]].player.pos, from);
    let said: Vec<String> = squad.events.iter().filter_map(|e| match e {
        AiEvent::Team { t, step, what, detail, .. } if step == "Search" => Some(format!("{t:.2} {what} {detail}")),
        AiEvent::Behaviour { t, slot, what } => Some(format!("{t:.2} {slot} {what}")),
        _ => None,
    }).collect();
    println!("answer {answer}: sent {sent}, {back} rounds back at the shots' place, the first member went {went:.0}; {said:?}");
    Some((back, sent, went))
}

// The owner's BT02 game: a searching team took fire from a shooter it did not see for 14 s and
// fired nothing back, while its search went on leading it to the next sector. With
// `contact_return_fire` the team answers as one on no order does: it holds and fires short bursts
// where the shots come from. Without it (as before version 45) it fires nothing.
#[test]
fn on_bt02_a_searching_team_under_fire_from_an_unseen_shooter_fires_back() {
    let Some((before, sent, _)) = bt02_searching_team_under_fire(false, 5.0) else { return };
    assert!(sent, "the search had the team on its way, as in the game");
    assert_eq!(before, 0, "without the rule the searching team fired back");
    let (after, _, _) = bt02_searching_team_under_fire(true, 5.0).unwrap();
    assert!(after >= BURST_ROUNDS as usize, "the searching team fired back only {after} rounds");
}

/// EP06 as the game builds it with no mission file of its own (none if its data is not here)
fn ep06_sim() -> Option<Sim> {
    let (map, model) = ("data/map/ep06/ep06.map", "data/character/team_hrt/blue_M_a.CRP");
    if !std::path::Path::new(map).exists() || !std::path::Path::new(model).exists() {
        println!("skipped: no EP06 data");
        return None;
    }
    let setup = crate::net::proto::Setup { map: map.to_string(), model: model.to_string(), mission: None, respawn: false, ..crate::net::lab::demo_setup() };
    let mut sim = crate::net::setup::build_sim(&setup).expect("ep06 builds");
    sim.smart_aim = true;
    sim.respawn = false;
    sim.god = true;
    Some(sim)
}

/// Where the unseen shooter of EP06's mark fired from, and a place near the mark's first man where the line to it is
/// open from the standing eye and stopped by a face from the crouched one: feet, and how far the crouched line goes
fn crouched_blocked_spot(sim: &Sim, from: V3) -> Option<(V3, f32)> {
    let params = sim.world.params();
    let mut best: Option<(V3, f32)> = None;
    for x in (-400..=400).step_by(20) {
        for z in (-400..=400).step_by(20) {
            let (px, pz) = (from[0] + x as f32, from[2] + z as f32);
            let Some(floor) = sim.world.ground_at(px, pz, from[1] + 100.0).filter(|f| (f - from[1]).abs() < 60.0) else { continue };
            let feet = [px, floor, pz];
            if sim.world.wall_clearance(&Player::new(feet)) < 0.0 {
                continue;
            }
            let (up, down) = ([px, floor + params.eye(false), pz], [px, floor + params.eye(true), pz]);
            let (d_up, d_down) = (dist3(up, SHOOTER), dist3(down, SHOOTER));
            if d_up < 800.0 {
                continue;
            }
            let (reach_up, reach_down) = (sim.shot_reach(up, SHOOTER), sim.shot_reach(down, SHOOTER));
            if reach_up >= d_up - 30.0 && reach_down < d_down - 150.0 && best.is_none_or(|b| reach_down > b.1) {
                best = Some((feet, reach_down));
            }
        }
    }
    best
}

/// The unseen shooter's gun on EP06, where the mark's terrorist stood
const SHOOTER: V3 = [32186.0, 33282.0, 33738.0];

/// An elite man on EP06 where the line to the mark's terrorist is open from his standing eye and shut by a face from his
/// crouched one, with the keys the brain gives him this tick (fire, and crouch): the keys he presses (`act`) hold the round
/// while the crouch would hide the terrorist behind the face, and let it go where it would not.
#[test]
fn a_member_who_crouches_this_tick_holds_a_round_the_crouched_eye_would_put_into_a_face() {
    let Some(mut sim) = ep06_sim() else { return };
    // Where a crouch puts the eye down at once; at the original's heights it sinks, and this tick's round leaves from above
    sim.set_eye_heights(false);
    assert_eq!(sim.add_player([32827.0, 32897.0, 32199.0]), Some(HUMAN));
    let Some((feet, crouched_reach)) = crouched_blocked_spot(&sim, [32703.0, 32897.0, 32195.0]) else { panic!("no spot with the line open standing and shut crouched") };
    println!("SPOT {feet:?}: crouched line stops at {crouched_reach:.0} of {:.0}", dist3(sim.eye_at(feet, true, None, 0), SHOOTER));
    let mut squad = Squad::new(Some(crate::net::tactics::Navigation::for_map(&sim, "ep06", None)));
    assert_eq!(squad.enlist_at(&mut sim, HUMAN, &[feet], 1).len(), 1);
    let slot = squad.members()[0].slot;
    sim.arm(slot, &[(gun(), 3)]);
    sim.players[slot].player = Player { on_ground: true, ..Player::new(feet) };
    sim.npcs = vec![silent_at([SHOOTER[0], 33117.0, SHOOTER[2]])];
    squad.set_ai(RainbowAi::Elite, 3);
    squad.set_switches(on());
    // One tick so that the brain has its state
    let input = stand(&sim);
    squad.tick(&mut sim, HUMAN, input);
    sim.players[slot].player = Player { on_ground: true, ..Player::new(feet) };
    assert!(!sim.players[slot].player.crouched);
    let mut wants = |crouch: bool, aim: V3| {
        let d = crate::sim::squad::elite::Decision { fire: true, crouch, target: Some((0, aim)), ..Default::default() };
        crate::sim::squad::elite::act::act(&mut squad, &sim, 0, &d).fire
    };
    // Crouching hides him: the round is held. Standing up (or staying so), it is not.
    assert!(!wants(true, SHOOTER), "a round went into the face that the crouch puts in his way");
    assert!(wants(false, SHOOTER), "he stays up and the line is open: the round goes");
    // A crouch that leaves the line open holds nothing: a point the crouched eye sees at the same distance
    let near = [feet[0] + 100.0, feet[1] + 110.0, feet[2] + 100.0];
    assert!(wants(true, near), "the crouched line is open and the round is held");
}

// ---- A team on its plan under fire (ours, elite)

/// Where an unseen shooter fires from, well beyond `AT_ONCE` down the plan's way
const AFAR: V3 = [100.0, 150.0, 5000.0];

/// Where the leg under test starts and ends
const LEG_FROM: V3 = [-300.0, 0.0, -300.0];
const LEG_TO: V3 = [-300.0, 0.0, 350.0];

/// The demo room with one armed elite man on a plan of one move from `LEG_FROM` to `LEG_TO`, of another team
/// than the player's, or (`watched`) of the team the player watches; a terrorist that never fires stands in
/// his view. The man's team is `team_of`.
fn on_the_plan(watched: bool) -> (Sim, Squad, usize) {
    let leg = [crate::plan::Step::MoveTo { at: LEG_TO, flag: 0 }];
    let (mut sim, mut squad) = room(0);
    let slot;
    if watched {
        // Watching, the player's own man is the AI's: the first of the watched team
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        slot = HUMAN;
        squad.others[0].set_plan(0, &leg, false);
    } else {
        squad.set_plan(0, &[], true);
        let mut t = squad.sibling();
        assert_eq!(t.raise_team(&mut sim, &[LEG_FROM], 0.0).len(), 1);
        t.set_plan(1, &leg, false);
        slot = t.members[0].slot;
        squad.add_team(t);
        sim.players[HUMAN].player = Player { on_ground: true, ..Player::new([420.0, 0.0, -420.0]) };
    }
    sim.arm(slot, &[(gun(), 3)]);
    sim.players[slot].player = Player { on_ground: true, ..Player::new(LEG_FROM) };
    sim.npcs = vec![silent_at([-300.0, 0.0, 480.0])];
    sim.npcs[0].health.hp = f32::MAX;
    squad.set_ai(RainbowAi::Elite, 3);
    (sim, squad, slot)
}

fn team_of(squad: &mut Squad) -> &mut Squad {
    &mut squad.others[0]
}

/// What the man did over `seconds`, a volley from `AFAR` at him every second while `firing` says so: for
/// each tick (time since the start, how far he went in it, whether he crouched)
fn under_fire(sim: &mut Sim, squad: &mut Squad, slot: usize, seconds: f32, firing: impl Fn(f32) -> bool) -> Vec<(f32, f32, bool)> {
    let (start, mut next, mut last) = (sim.time, sim.time, sim.players[slot].player.pos);
    let mut out = Vec::new();
    while sim.time - start < seconds {
        sim.npcs[0].health.hp = f32::MAX;
        let input = stand(sim);
        squad.tick(sim, HUMAN, input);
        if sim.time >= next {
            next += 1.0;
            if firing(sim.time - start) {
                let eye = sim.eye(slot);
                let on = unit3(sub(eye, AFAR));
                let shot = Event::CharacterShot { npc: 0, start: AFAR, end: [eye[0] + on[0] * 300.0, eye[1] + on[1] * 300.0, eye[2] + on[2] * 300.0] };
                team_of(squad).elite_after_tick(sim, usize::MAX, &[shot], &Default::default());
            }
        }
        let p = &sim.players[slot].player;
        out.push((sim.time - start, crate::sim::squad::flat(last, p.pos), p.crouched));
        last = p.pos;
    }
    out
}

/// The longest stretch, seconds, in which he did not move, before he was near the leg's end
fn longest_still(run: &[(f32, f32, bool)]) -> f32 {
    let (mut since, mut most, mut way) = (None, 0.0f32, 0.0);
    for &(t, step, _) in run {
        way += step;
        if way > LEG_TO[2] - LEG_FROM[2] - 120.0 {
            break;
        }
        if step < 0.5 {
            most = most.max(t - *since.get_or_insert(t));
        } else {
            since = None;
        }
    }
    most
}

#[test]
fn a_man_on_his_plan_shot_at_from_afar_stops_and_crouches() {
    for watched in [false, true] {
        let (mut sim, mut squad, slot) = on_the_plan(watched);
        let run = under_fire(&mut sim, &mut squad, slot, 6.0, |t| t > 0.9);
        let held: Vec<_> = run.iter().filter(|r| r.0 > 2.5).collect();
        assert!(held.iter().all(|r| r.1 < 0.5 && r.2), "watched {watched}: he walks on: {:?}", held.iter().step_by(15).collect::<Vec<_>>());
        assert!(run.iter().any(|r| r.0 < 0.9 && r.1 > 0.5), "he never set out");
    }
}

// The player's own go wins: passes before the rule and after it
#[test]
fn a_man_on_the_players_own_go_keeps_going_under_fire() {
    let (mut sim, mut squad, slot) = on_the_plan(false);
    squad.others[0].push_front(crate::plan::Step::MoveTo { at: LEG_TO, flag: 0 });
    let run = under_fire(&mut sim, &mut squad, slot, 3.0, |t| t > 0.9);
    let z = sim.players[slot].player.pos[2];
    assert!(z > 100.0 && !run.iter().any(|r| r.0 < 2.5 && r.2), "he stopped at {z}");
}

#[test]
fn when_the_fire_stops_the_leg_is_done() {
    for watched in [false, true] {
        let (mut sim, mut squad, slot) = on_the_plan(watched);
        let run = under_fire(&mut sim, &mut squad, slot, 14.0, |t| t > 0.9 && t < 4.0);
        let still = longest_still(&run[..(9.0 / crate::sim::TICK) as usize]);
        assert!(still > ORIGIN_HOLD, "watched {watched}: held {still} s");
        assert!(sim.players[slot].player.pos[2] > 250.0, "watched {watched}: {:?}", sim.players[slot].player.pos);
    }
}

// Standing him up again in the same line undoes the hold: the rest of the way he goes low for a while
#[test]
fn after_a_hold_he_goes_on_crouched() {
    for watched in [false, true] {
        let (mut sim, mut squad, slot) = on_the_plan(watched);
        let run = under_fire(&mut sim, &mut squad, slot, 14.0, |t| t > 0.9 && t < 4.0);
        let walked: Vec<_> = run.iter().filter(|r| r.0 > 2.0 && r.1 > 0.5).collect();
        assert!(!walked.is_empty() && walked.iter().all(|r| r.2), "watched {watched}: he stands up: {}", walked.iter().filter(|r| !r.2).count());
    }
}

#[test]
fn when_the_fire_never_stops_the_leg_is_still_done_after_the_cap() {
    use crate::sim::brain::pinned::HOLD_CAP;
    for watched in [false, true] {
        let (mut sim, mut squad, slot) = on_the_plan(watched);
        let run = under_fire(&mut sim, &mut squad, slot, HOLD_CAP + 18.0, |t| t > 0.9);
        let still = longest_still(&run);
        assert!(still > HOLD_CAP - 3.0 && still <= HOLD_CAP + 1.0, "watched {watched}: held {still} s");
        assert!(sim.players[slot].player.pos[2] > 250.0, "watched {watched}: {:?}", sim.players[slot].player.pos);
        assert!(team_of(&mut squad).team.current().is_none(), "watched {watched}: the leg is not done");
    }
}

// The man who shot is the one that counts: seeing another terrorist does not make him stand in the open line
#[test]
fn hit_by_one_he_cannot_see_while_seeing_another_a_member_reacts() {
    let (mut sim, mut squad, slots) = scene(1, on());
    sim.npcs = vec![silent_at([-300.0, 0.0, 200.0])];
    play(&mut sim, &mut squad, 1.0, None, &[], |_, _| {});
    assert!(!squad.members()[0].seen.is_empty(), "he does not see the one in front");
    sim.players[slots[0]].hp -= 10.0;
    volley(&sim, &mut squad, &slots);
    play(&mut sim, &mut squad, 0.5, None, &[], |_, _| {});
    let evaded = squad.events.iter().any(|e| matches!(e, AiEvent::Behaviour { slot, what: "evade", .. } if *slot == slots[0]));
    assert!(evaded, "no reaction: {:?}", squad.events);
}

/// Where the second man of the team starts: aside, out of the way of the fire at the first
const ASIDE: V3 = [-500.0, 0.0, -300.0];

/// `on_the_plan` with a second man in the team, at `ASIDE`. With `in_view` the terrorist stands where the
/// team sees him; without it he is where the shots come from, out of sight. The leader's and the mate's slots
fn two_on_the_plan(watched: bool, in_view: bool) -> (Sim, Squad, usize, usize) {
    let leg = [crate::plan::Step::MoveTo { at: LEG_TO, flag: 0 }];
    let (mut sim, mut squad) = room(usize::from(watched));
    let slots: Vec<usize>;
    if watched {
        assert_eq!(squad.observe(&mut sim, HUMAN), Some(HUMAN));
        slots = squad.others[0].members().iter().map(|m| m.slot).collect();
        squad.others[0].set_plan(0, &leg, false);
    } else {
        squad.set_plan(0, &[], true);
        let mut t = squad.sibling();
        assert_eq!(t.raise_team(&mut sim, &[LEG_FROM, ASIDE], 0.0).len(), 2);
        t.set_plan(1, &leg, false);
        slots = t.members.iter().map(|m| m.slot).collect();
        squad.add_team(t);
        sim.players[HUMAN].player = Player { on_ground: true, ..Player::new([420.0, 0.0, -420.0]) };
    }
    for (&slot, at) in slots.iter().zip([LEG_FROM, ASIDE]) {
        sim.arm(slot, &[(gun(), 3)]);
        sim.players[slot].player = Player { on_ground: true, ..Player::new(at) };
    }
    sim.npcs = vec![silent_at(if in_view { [-300.0, 0.0, 480.0] } else { [AFAR[0], 0.0, AFAR[2]] })];
    sim.npcs[0].health.hp = f32::MAX;
    squad.set_ai(RainbowAi::Elite, 3);
    (sim, squad, slots[0], slots[1])
}

/// Whether the man stands still and crouched through `seconds`, no shot more being fired
fn still_and_down(sim: &mut Sim, squad: &mut Squad, slot: usize, seconds: f32) -> bool {
    under_fire(sim, squad, slot, seconds, |_| false).iter().skip(15).all(|r| r.1 < 0.5 && r.2)
}

#[test]
fn a_mate_not_shot_at_stops_with_the_man_who_is() {
    for watched in [false, true] {
        let (mut sim, mut squad, first, mate) = two_on_the_plan(watched, false);
        under_fire(&mut sim, &mut squad, first, 2.5, |t| t > 0.9);
        assert!(still_and_down(&mut sim, &mut squad, mate, 1.5), "watched {watched}: the mate walks on");
    }
}

#[test]
fn a_man_fallen_to_fire_from_afar_stops_the_others() {
    for watched in [false, true] {
        let (mut sim, mut squad, first, mate) = two_on_the_plan(watched, false);
        under_fire(&mut sim, &mut squad, first, 0.9, |_| false);
        // The one shot that fells him: he is down when the team hears of it
        let eye = sim.eye(first);
        let shot = Event::CharacterShot { npc: 0, start: AFAR, end: eye };
        sim.players[first].hp = 0.0;
        team_of(&mut squad).elite_after_tick(&sim, usize::MAX, &[shot, felled(first)], &Default::default());
        under_fire(&mut sim, &mut squad, mate, 0.5, |_| false);
        assert!(still_and_down(&mut sim, &mut squad, mate, 2.0), "watched {watched}: the mate walks on");
    }
}

#[test]
fn a_mate_who_is_engaged_is_left_to_his_fight() {
    let (mut sim, mut squad, first, mate) = two_on_the_plan(false, true);
    under_fire(&mut sim, &mut squad, first, 3.0, |t| t > 0.9);
    assert!(squad.others[0].members().iter().any(|m| m.slot == mate && m.target.is_some()), "the mate sees no one");
    let pinned = |slot: usize| squad.events.iter().chain(&squad.others[0].events).any(|e| matches!(e, AiEvent::Behaviour { slot: s, what: "pinned", .. } if *s == slot));
    assert!(pinned(first) && !pinned(mate));
}

/// A terrorist's kill of the man at `victim`, as the game tells it
fn felled(victim: usize) -> Event {
    Event::Kill { killer: None, victim, cause: crate::sim::Cause::Terrorist, killer_joined: 0, victim_joined: 0, killer_name: String::new(), victim_name: String::new() }
}

// A man a grenade or a friend's round felled is not one the distant round felled
#[test]
fn a_man_fallen_to_something_else_as_a_round_passes_does_not_stop_the_others() {
    let (mut sim, mut squad, first, mate) = two_on_the_plan(false, false);
    under_fire(&mut sim, &mut squad, first, 0.9, |_| false);
    let eye = sim.eye(first);
    let shot = Event::CharacterShot { npc: 0, start: AFAR, end: eye };
    sim.players[first].hp = 0.0;
    team_of(&mut squad).elite_after_tick(&sim, usize::MAX, &[shot], &Default::default());
    assert!(team_of(&mut squad).elite.as_ref().unwrap().pin.fire.is_none());
    let _ = mate;
}

// A round that passed near him only beyond a wall did not come near a man in the open
#[test]
fn a_round_stopped_by_a_wall_beside_him_does_not_hold_the_team() {
    let (mut sim, mut squad, first, _) = two_on_the_plan(false, false);
    under_fire(&mut sim, &mut squad, first, 0.9, |_| false);
    // The man just inside the room's wall, the round ending on its far side
    let out = -crate::demo::WIDTH / 2.0;
    sim.players[first].player.pos[0] = out + 30.0;
    let eye = sim.eye(first);
    let shot = Event::CharacterShot { npc: 0, start: [out - 3000.0, eye[1], eye[2]], end: [out - 10.0, eye[1], eye[2]] };
    team_of(&mut squad).elite_after_tick(&sim, usize::MAX, &[shot], &Default::default());
    assert!(team_of(&mut squad).elite.as_ref().unwrap().pin.fire.is_none());
}

// A go code is never lost: given while the team is held on the way to its wait, the wait takes it
#[test]
fn a_go_code_given_while_the_team_is_held_is_not_lost() {
    // Without the plan's own execution, by which a wait takes only a code given once it is come to
    let (mut sim, mut squad, slot) = on_the_plan(false);
    sim.plan_execution = false;
    let on = [LEG_TO[0] + 600.0, 0.0, LEG_TO[2]];
    let plan = [crate::plan::Step::MoveTo { at: LEG_TO, flag: 0 }, crate::plan::Step::WaitFor { code: 0 }, crate::plan::Step::MoveTo { at: on, flag: 0 }];
    squad.others[0].set_plan(1, &plan, false);
    under_fire(&mut sim, &mut squad, slot, 4.0, |t| t > 0.9);
    assert!(squad.others[0].held_by_fire(), "not held");
    squad.give_go_code(&sim, 0);
    under_fire(&mut sim, &mut squad, slot, 25.0, |_| false);
    assert!(sim.players[slot].player.pos[0] > LEG_TO[0] + 300.0, "{:?}", sim.players[slot].player.pos);
}

// The player's own Go wins, to the very point the team walks to as to any other
#[test]
fn the_players_go_to_the_point_under_way_lifts_the_hold() {
    let (mut sim, mut squad) = room(1);
    squad.set_plan(0, &[crate::plan::Step::MoveTo { at: LEG_TO, flag: 0 }], false);
    let slot = squad.members[0].slot;
    sim.arm(slot, &[(gun(), 3)]);
    sim.players[slot].player = Player { on_ground: true, ..Player::new(LEG_FROM) };
    sim.players[HUMAN].player = Player { on_ground: true, ..Player::new([420.0, 0.0, -420.0]) };
    sim.npcs = vec![silent_at([AFAR[0], 0.0, AFAR[2]])];
    squad.set_ai(RainbowAi::Elite, 3);
    for tick in 0..90 {
        if tick == 30 {
            squad.send_to(&sim, HUMAN, LEG_TO);
        }
        sim.npcs[0].health.hp = f32::MAX;
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if tick > 30 && tick % 15 == 0 {
            let eye = sim.eye(slot);
            let on = unit3(sub(eye, AFAR));
            let shot = Event::CharacterShot { npc: 0, start: AFAR, end: [eye[0] + on[0] * 300.0, eye[1] + on[1] * 300.0, eye[2] + on[2] * 300.0] };
            squad.elite_after_tick(&sim, HUMAN, &[shot], &Default::default());
        }
    }
    assert!(!squad.held_by_fire(), "held against the player's order");
}

// No point of the plan is given up for the time a team was held
#[test]
fn a_leader_held_while_he_looks_for_a_way_skips_no_point() {
    let (mut sim, mut squad, slot) = on_the_plan(false);
    // The leg that walks its points, which gives one up when he sees no way
    sim.plan_execution = true;
    under_fire(&mut sim, &mut squad, slot, 4.0, |t| t > 0.9);
    let t = team_of(&mut squad);
    assert!(t.held_by_fire(), "not held");
    let done = t.team.finished;
    t.members[0].lost = true;
    for _ in 0..120 {
        t.run_team(&mut sim, None, [f32::NEG_INFINITY; 4]);
        sim.time += crate::sim::TICK;
    }
    assert_eq!(t.team.finished, done, "the point was given up");
    // Not held, the same man gives it up: so it was the hold that kept it
    t.elite.as_mut().unwrap().minds[0].pinned.held = false;
    t.members[0].lost = true;
    t.run_team(&mut sim, None, [f32::NEG_INFINITY; 4]);
    assert_eq!(t.team.finished, done + 1, "the test never came to the giving up");
}

/// `apply`'s answer for a man under the hold's crouch, given `d`
fn after_pin(sim: &mut Sim, squad: &mut Squad, held: bool, d: Decision) -> Decision {
    let t = team_of(squad);
    let st = t.elite.as_mut().unwrap();
    st.pin.fire = Some((sim.time, AFAR));
    st.minds[0].pinned.held = held;
    let mut all = vec![d];
    super::super::pinned::apply(t, sim, &mut all);
    all[0]
}

#[test]
fn a_man_running_from_a_grenade_runs_upright_and_a_blitz_team_keeps_its_speed() {
    let (mut sim, mut squad, slot) = on_the_plan(false);
    under_fire(&mut sim, &mut squad, slot, 0.5, |_| false);
    assert!(after_pin(&mut sim, &mut squad, false, Decision::default()).crouch);
    team_of(&mut squad).elite.as_mut().unwrap().minds[0].react.set_fleeing();
    assert!(!after_pin(&mut sim, &mut squad, false, Decision::default()).crouch, "from a grenade he crouches");
    team_of(&mut squad).elite.as_mut().unwrap().minds[0].react = Default::default();
    team_of(&mut squad).team.speed = crate::plan::RoeSpeed::Blitz;
    assert!(!after_pin(&mut sim, &mut squad, false, Decision::default()).crouch, "the plan's speed was changed");
}

#[test]
fn a_held_man_still_steps_aside_from_a_friend_in_his_line() {
    let (mut sim, mut squad, slot) = on_the_plan(false);
    under_fire(&mut sim, &mut squad, slot, 0.5, |_| false);
    let aside = Decision { aside: true, stop: false, goal: Some([1.0, 0.0, 1.0]), ..Decision::default() };
    let out = after_pin(&mut sim, &mut squad, true, aside);
    assert!(!out.stop && out.goal == aside.goal, "{out:?}");
}

// A team with a hostage in tow goes on: the hostage must not be left standing in the open
#[test]
fn a_team_with_a_hostage_following_is_not_held() {
    let (mut sim, mut squad, slot) = on_the_plan(false);
    let n = sim.npcs.len();
    sim.npcs.push(crate::sim::Npc { pos: LEG_FROM, floor: 0.0, name: "Hostage1".into(), ..crate::sim::Npc::default() });
    let mut roles = vec![crate::sim::rules::Role::Terrorist; n];
    roles.push(crate::sim::rules::Role::Hostage);
    sim.start_rules(crate::sim::rules::MissionRules::new(crate::mission::Kind::Classic, crate::objectives::VicCond::parse(crate::objectives::KILL_ALL), roles, None));
    sim.tell_hostage(n, crate::sim::rules::Care::Following(slot));
    // Hostages keep to an escorting team
    squad.others[0].team.mode = crate::plan::RoeMode::Escort;
    under_fire(&mut sim, &mut squad, slot, 4.0, |t| t > 0.9);
    assert!(!squad.others[0].held_by_fire());
}

/// Two members 16 m behind the player on an open floor, answering shots from `ORIGIN` for `seconds`:
/// only heard (`at` empty) or passing the heads of `at`. How near each came to the player, and
/// whether each was ever crouched
fn far_behind(aimed: bool, seconds: f32) -> (Vec<f32>, Vec<bool>) {
    let (mut sim, mut squad, slots) = scene(2, on());
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 6000.0, &[]);
    // The one terrorist is out of everyone's sight
    sim.npcs = vec![silent_at([0.0, 0.0, 60000.0])];
    // (no walk grid: the floor is open)
    squad.nav = None;
    for (i, &slot) in slots.iter().enumerate() {
        sim.players[slot].player = Player { on_ground: true, ..Player::new([200.0 * i as f32, 0.0, -1600.0]) };
    }
    sim.players[HUMAN].player = Player { on_ground: true, ..Player::new([0.0, 0.0, 0.0]) };
    let mut low = vec![false; slots.len()];
    let mut near = vec![f32::MAX; slots.len()];
    let mut next = sim.time;
    for _ in 0..(seconds / crate::sim::TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if sim.time >= next {
            next += 1.0;
            if aimed {
                volley(&sim, &mut squad, &slots);
            } else {
                for m in squad.elite.as_mut().expect("elite").minds.iter_mut() {
                    m.shooter.take(ORIGIN, sim.time);
                }
            }
        }
        for (k, &slot) in slots.iter().enumerate() {
            low[k] |= sim.players[slot].player.crouched;
            near[k] = near[k].min(crate::sim::squad::flat(sim.players[slot].player.pos, sim.players[HUMAN].player.pos));
        }
    }
    (near, low)
}

#[test]
fn keepup_far_behind_a_shot_only_heard_does_not_hold_them() {
    // 16 m at a run of some 3.5 m a second, and a little
    let (near, _) = far_behind(false, 7.0);
    assert!(near.iter().all(|&d| d < 500.0), "{near:?}");
}

#[test]
fn keepup_far_behind_a_man_under_aimed_fire_still_gets_down() {
    let (near, low) = far_behind(true, 4.0);
    assert!(low.iter().all(|&l| l), "{low:?} {near:?}");
}

// A team the AI leads, no player at the head of the file: its leader is the one followed
#[test]
fn keepup_far_behind_an_ai_leader_a_shot_only_heard_does_not_hold_his_man() {
    let (mut sim, mut squad, slots) = scene(2, on());
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 6000.0, &[]);
    sim.npcs = vec![silent_at([0.0, 0.0, 60000.0])];
    squad.nav = None;
    for (i, &slot) in slots.iter().enumerate() {
        sim.players[slot].player = Player { on_ground: true, ..Player::new([0.0, 0.0, -1600.0 * i as f32]) };
    }
    sim.players[HUMAN].active = false;
    let mut next = sim.time;
    for _ in 0..(7.0 / crate::sim::TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if sim.time >= next {
            next += 1.0;
            squad.elite.as_mut().expect("elite").minds[1].shooter.take(ORIGIN, sim.time);
        }
    }
    let gap = crate::sim::squad::flat(sim.players[slots[0]].player.pos, sim.players[slots[1]].player.pos);
    assert!(gap < 500.0, "{gap}");
}

/// Where a far shot at nobody of the team leaves its gun: behind the members and to one side
const FAR: V3 = [400.0, 150.0, -420.0];

/// Puts a terrorist down, so that no one takes him for a shooter seen
fn fall(n: &mut Npc) {
    n.health.state = crate::combat::NpcState::Dead { motion: "x", start: 0.0 };
}

/// A shot of terrorist 0's from `from` to `end`, with its gun's sound, as the game gives them: heard
/// by whoever it carries to. The terrorist stands under the muzzle, dead to the eye, so no one
/// fights him. Given to the squad as the game's tick would give it
fn fire_from(sim: &mut Sim, squad: &mut Squad, from: V3, end: V3) {
    sim.npcs[0] = silent_at([from[0], 0.0, from[2]]);
    fall(&mut sim.npcs[0]);
    let events = vec![
        Event::Sound { name: "gun.wav".to_string(), at: Some([from[0], 0.0, from[2]]), gain: 1.0, by: Some(crate::sim::SoundBy::Npc(0)) },
        Event::CharacterShot { npc: 0, start: from, end },
    ];
    squad.elite_after_tick(sim, HUMAN, &events, &Default::default());
}

/// A shot from `FAR` that goes nowhere near any man of the room
fn far_shot(sim: &mut Sim, squad: &mut Squad) {
    fire_from(sim, squad, FAR, [420.0, 150.0, -200.0]);
}

/// The members answering a shot from `at`
fn answering(squad: &Squad, at: V3) -> Vec<usize> {
    let st = squad.elite.as_ref().expect("elite");
    (0..squad.members().len()).filter(|&k| st.minds[k].shooter.origin() == Some(at)).collect()
}

/// The three-man scene, the looks taken by the rules of now, after a moment to settle
fn three(watched: bool) -> (Sim, Squad, Vec<usize>) {
    let (mut sim, mut squad, slots) = scene(3, on());
    sim.heard_look = true;
    if watched {
        // No player at the head of the file: its first man leads
        sim.players[HUMAN].active = false;
    }
    play(&mut sim, &mut squad, 0.5, None, &[], |_, _| {});
    (sim, squad, slots)
}

/// `slot` with a grenade in the hand, or not
fn grenade_up(sim: &mut Sim, slot: usize, up: bool) {
    sim.players[slot].equipped_grenade = up;
}

#[test]
fn cover_a_far_shot_only_heard_turns_one_man_and_the_rest_keep_their_look() {
    let (mut sim, mut squad, _) = three(false);
    let before: Vec<f32> = (0..3).map(|k| off(&sim, &squad, k, FAR)).collect();
    far_shot(&mut sim, &mut squad);
    let one = answering(&squad, FAR);
    assert_eq!(one.len(), 1, "{one:?}");
    // The one who has to turn least
    let least = (0..3).min_by(|&a, &b| before[a].total_cmp(&before[b])).unwrap();
    println!("off the far place before {before:?}, answering {one:?}");
    assert!(before[one[0]] <= before[least] + 0.5, "{before:?} {one:?}");
    // A second shot from about there is his too
    play(&mut sim, &mut squad, 1.0, None, &[], |_, _| {});
    far_shot(&mut sim, &mut squad);
    assert_eq!(answering(&squad, FAR), one);
    play(&mut sim, &mut squad, 1.0, None, &[], |_, _| {});
    let after: Vec<f32> = (0..3).map(|k| off(&sim, &squad, k, FAR)).collect();
    // The others look where they would with no shot at all
    let quiet = quiet(2.0);
    println!("after {after:?}, with no shot {quiet:?}");
    assert!(after[one[0]] < 15.0, "{after:?}");
    for k in (0..3).filter(|&k| k != one[0]) {
        assert!((after[k] - quiet[k]).abs() < 5.0, "man {k} was turned: {quiet:?} with no shot, {after:?}");
    }
}

/// How far off `FAR` each of the three looks after `seconds` more with no shot at all
fn quiet(seconds: f32) -> Vec<f32> {
    let (mut sim, mut squad, _) = three(false);
    play(&mut sim, &mut squad, seconds, None, &[], |_, _| {});
    (0..3).map(|k| off(&sim, &squad, k, FAR)).collect()
}

#[test]
fn cover_with_the_leaders_grenade_up_nobody_answers_a_far_shot() {
    // The player leading, and a team under its own first man
    for watched in [false, true] {
        let (mut sim, mut squad, slots) = three(watched);
        let lead = if watched { slots[0] } else { HUMAN };
        // One already answering when the grenade comes out gives it up
        far_shot(&mut sim, &mut squad);
        assert_eq!(answering(&squad, FAR).len(), 1);
        grenade_up(&mut sim, lead, true);
        play(&mut sim, &mut squad, 2.0 * crate::sim::TICK, None, &[], |_, _| {});
        grenade_up(&mut sim, lead, true);
        assert_eq!(answering(&squad, FAR), Vec::<usize>::new(), "watched {watched}");
        far_shot(&mut sim, &mut squad);
        assert_eq!(answering(&squad, FAR), Vec::<usize>::new(), "watched {watched}");
        // Let go and gone from the hand: heard shots are answered again
        sim.players[lead].throw = Some(crate::sim::Throw { start: sim.time, charge: 1.0, thrown: true, motion: 0, length: 1.0 });
        far_shot(&mut sim, &mut squad);
        assert_eq!(answering(&squad, FAR).len(), 1, "watched {watched}");
    }
}

#[test]
fn cover_a_shot_at_the_followed_player_takes_the_place_of_a_heard_one_for_all() {
    let (mut sim, mut squad, _) = three(false);
    far_shot(&mut sim, &mut squad);
    play(&mut sim, &mut squad, 0.5, None, &[], |_, _| {});
    // From 6 m, through the player's chest
    let eye = sim.eye(HUMAN);
    let from = [eye[0] + 600.0, eye[1], eye[2]];
    fire_from(&mut sim, &mut squad, from, [eye[0], eye[1] - 40.0, eye[2]]);
    assert_eq!(answering(&squad, from), vec![0, 1, 2]);
}

#[test]
fn cover_a_shot_at_a_member_turns_all_who_hear_it() {
    let (mut sim, mut squad, slots) = three(false);
    let eye = sim.eye(slots[1]);
    let from = [eye[0], eye[1], eye[2] + 700.0];
    fire_from(&mut sim, &mut squad, from, [eye[0], eye[1] - 40.0, eye[2]]);
    assert_eq!(answering(&squad, from), vec![0, 1, 2]);
}

#[test]
fn cover_a_man_of_another_team_hit_far_off_turns_no_second_man() {
    let (mut sim, mut squad, _) = three(false);
    let other = sim.add_player([2500.0, 0.0, 2500.0]).expect("a slot");
    let events = vec![
        Event::Sound { name: "gun.wav".to_string(), at: Some([FAR[0], 0.0, FAR[2]]), gain: 1.0, by: Some(crate::sim::SoundBy::Npc(0)) },
        Event::OperativeHit { player: other, zone: 1, from: FAR },
        Event::CharacterShot { npc: 0, start: FAR, end: [2500.0, 100.0, 2500.0] },
    ];
    sim.npcs[0] = silent_at([FAR[0], 0.0, FAR[2]]);
    fall(&mut sim.npcs[0]);
    squad.elite_after_tick(&sim, HUMAN, &events, &Default::default());
    let one = answering(&squad, FAR);
    assert_eq!(one.len(), 1, "{one:?}");
    play(&mut sim, &mut squad, 0.5, None, &[], |_, _| {});
    let quiet = quiet(0.5);
    for k in (0..3).filter(|&k| k != one[0]) {
        let after = off(&sim, &squad, k, FAR);
        assert!((after - quiet[k]).abs() < 5.0, "man {k} was turned: {} with no shot, {after}", quiet[k]);
    }
}

/// Seven seconds on an open floor, two members 16 m from the unseen terrorist: how much nearer each
/// came. `at_them`: his volleys pass their heads; else one goes by far from them each second.
/// `player`: they follow the player, who stands behind them; else their first man leads
fn came_nearer(player: bool, at_them: bool) -> Vec<f32> {
    let (mut sim, mut squad, slots) = scene(2, on());
    sim.heard_look = true;
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 6000.0, &[]);
    squad.nav = None;
    for (i, &slot) in slots.iter().enumerate() {
        sim.players[slot].player = Player { on_ground: true, ..Player::new([200.0 * i as f32, 0.0, -2000.0]) };
    }
    sim.players[HUMAN].player = Player { on_ground: true, ..Player::new([-150.0, 0.0, -2100.0]) };
    sim.players[HUMAN].active = player;
    let from = [0.0, 150.0, 400.0];
    let before: Vec<f32> = slots.iter().map(|&s| flat(sim.players[s].player.pos, from)).collect();
    let mut nearest = before.clone();
    let mut next = sim.time;
    for _ in 0..(7.0 / crate::sim::TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if sim.time >= next {
            next += 1.0;
            if at_them {
                sim.npcs[0] = silent_at([from[0], 0.0, from[2]]);
                fall(&mut sim.npcs[0]);
                volley_from(&sim, &mut squad, from, &slots);
            } else {
                fire_from(&mut sim, &mut squad, from, [900.0, 150.0, 600.0]);
            }
        }
        for (k, &s) in slots.iter().enumerate() {
            nearest[k] = nearest[k].min(flat(sim.players[s].player.pos, from));
        }
    }
    before.iter().zip(&nearest).map(|(b, n)| b - n).collect()
}

#[test]
fn cover_behind_a_player_on_follow_nobody_closes_on_a_shooter() {
    for at_them in [false, true] {
        let came = came_nearer(true, at_them);
        println!("behind the player, at them {at_them}: came nearer by {came:?}");
        assert!(came.iter().all(|c| *c < 60.0), "at them {at_them}: {came:?}");
    }
}

#[test]
fn cover_a_team_under_its_own_man_closes_only_for_a_shot_at_it() {
    let heard = came_nearer(false, false);
    assert!(heard.iter().all(|c| *c < 60.0), "a shot only heard: {heard:?}");
    let shot_at = came_nearer(false, true);
    assert!(shot_at.iter().any(|c| *c > 150.0), "a shot at it: {shot_at:?}");
}

/// A team on BT09 following the player, who stands at `player` facing `face`, its men at `men`
/// (where, facing). None without the game's data
fn bt09(player: (V3, f32), men: &[(V3, f32)]) -> Option<(Sim, Squad, Vec<usize>, Input)> {
    let (mut sim, _) = level("BT09")?;
    sim.rules = None;
    sim.reaches.insert("gun.wav".to_string(), 5000.0);
    sim.npcs = vec![silent_at([0.0, 0.0, 0.0])];
    fall(&mut sim.npcs[0]);
    sim.players[HUMAN].player = Player { on_ground: true, ..Player::new(player.0) };
    let mut input = Input::default();
    input.set_look(player.1, 0.0);
    sim.players[HUMAN].look = (input.yaw, input.pitch);
    sim.arm(HUMAN, &[(gun(), 3)]);
    let nav = crate::sim::squad::Navigation::for_squad_from(&sim, &crate::sim::squad::tests::map_file("BT09"), &[player.0]);
    let mut squad = Squad::new(Some(nav));
    let spots: Vec<V3> = men.iter().map(|m| m.0).collect();
    let slots = squad.enlist_at(&mut sim, HUMAN, &spots, men.len());
    assert_eq!(slots.len(), men.len());
    for (&slot, &(at, face)) in slots.iter().zip(men) {
        sim.arm(slot, &[(gun(), 3)]);
        sim.players[slot].player = Player { on_ground: true, ..Player::new(at) };
        let mut look = Input::default();
        look.set_look(face, 0.0);
        sim.players[slot].look = (look.yaw, look.pitch);
    }
    squad.set_ai(RainbowAi::Elite, 5);
    sim.heard_look = true;
    Some((sim, squad, slots, input))
}

// The owner's play (2026-12-31): a far shot at another team, and a terrorist walks in beside the
// player while his followers look at the far one. With the file's own sectors as they fall here
// none of the three has him in view before he fired, with or without the grenade, so only who
// answers the far shot is asked; the run prints where each looks
#[test]
fn cover_bt09_the_far_shot_turns_one_man_or_with_the_grenade_up_none() {
    let Some((one, _)) = walk_in(false) else { return };
    assert_eq!(one.len(), 1, "{one:?}");
    let (none, _) = walk_in(true).expect("the data was there");
    assert_eq!(none.len(), 0, "{none:?}");
}

/// The walk in, the player with a grenade in his hand or not: who answered the far shot, and who
/// saw the man first and when, if anyone. None without the game's data
fn walk_in(grenade: bool) -> Option<(Vec<usize>, Option<(usize, f32)>)> {
    let y = 32767.0;
    let (mut sim, mut squad, slots, input) = bt09(([31551.0, y, 28458.0], 47.0), &[([31635.0, y, 28567.0], 106.0), ([31822.0, y, 28705.0], 68.0), ([31963.0, y, 28742.0], 227.0)])?;
    let far = [32376.0, 32997.0, 31819.0];
    let path: [(f32, [f32; 2]); 3] = [(0.0, [31109.0, 29426.0]), (1.02, [31103.0, 29028.0]), (2.03, [31101.0, 28930.0])];
    sim.npcs.push(silent_at([path[0].1[0], y, path[0].1[1]]));
    sim.npcs[1].health.hp = f32::MAX;
    let start = sim.time;
    let (mut shot, mut seen) = (None, None);
    // To when he fired, 2.22 s on
    while sim.time - start < 2.22 {
        let t = sim.time - start;
        let at = path.windows(2).find(|w| t <= w[1].0).map_or(path[2].1, |w| {
            let a = (t - w[0].0) / (w[1].0 - w[0].0);
            [0, 1].map(|i| w[0].1[i] + (w[1].1[i] - w[0].1[i]) * a)
        });
        sim.npcs[1].pos = [at[0], y, at[1]];
        sim.npcs[1].floor = y;
        sim.players[HUMAN].equipped_grenade = grenade;
        squad.tick(&mut sim, HUMAN, input);
        if shot.is_none() && t >= 0.62 {
            fire_from(&mut sim, &mut squad, far, [31900.0, 32900.0, 31000.0]);
            shot = Some(answering(&squad, far));
        }
        if seen.is_none() {
            seen = squad.members().iter().position(|m| m.seen.contains(&1)).map(|k| (k, sim.time - start));
        }
    }
    let n = sim.npcs[1].pos;
    let offs: Vec<f32> = (0..slots.len()).map(|k| off(&sim, &squad, k, [n[0], sim.eye(slots[k])[1], n[2]])).collect();
    let shot = shot.expect("the far shot was fired");
    println!("grenade {grenade}: answering {shot:?}, seen {seen:?}, degrees off the man at the end {offs:?}");
    Some((shot, seen))
}

// The owner's play (2026-12-31): a follower left the standing player and walked out in front of him
#[test]
fn cover_bt09_a_follower_does_not_walk_out_in_front_of_the_standing_player() {
    let y = 32767.0;
    let Some((mut sim, mut squad, slots, input)) = bt09(([31205.0, y, 28645.0], 6.0), &[([31278.0, y, 28656.0], 17.0)]) else { return };
    for _ in 0..(0.5 / crate::sim::TICK) as usize {
        squad.tick(&mut sim, HUMAN, input);
    }
    let from = sim.players[slots[0]].player.pos;
    let far = [31234.0, 32997.0, 30934.0];
    fire_from(&mut sim, &mut squad, far, [31561.0, 32967.0, 30253.0]);
    let mut widest: (f32, V3) = (0.0, from);
    for _ in 0..(6.0 / crate::sim::TICK) as usize {
        squad.tick(&mut sim, HUMAN, input);
        let at = sim.players[slots[0]].player.pos;
        if flat(at, from) > widest.0 {
            widest = (flat(at, from), at);
        }
    }
    println!("from {from:?}, furthest {widest:?}, ended {:?}", sim.players[slots[0]].player.pos);
    assert!(widest.0 < 150.0, "he left his place: {widest:?}");
}

/// The members' scene on an open floor with `walls`, the player behind them following nobody's
/// orders but his own; no walk grid
fn walled(count: usize, walls: &[(V3, V3)]) -> (Sim, Squad, Vec<usize>) {
    let (mut sim, mut squad, slots) = scene(count, on());
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 6000.0, walls);
    squad.nav = None;
    for (i, &slot) in slots.iter().enumerate() {
        sim.players[slot].player = Player { on_ground: true, ..Player::new([200.0 * i as f32, 0.0, -300.0]) };
    }
    // Off to one side, so that a shot at him passes no member
    sim.players[HUMAN].player = Player { on_ground: true, ..Player::new([-250.0, 0.0, -400.0]) };
    (sim, squad, slots)
}

/// A wall right across the room between the members and the far end
const WALL: (V3, V3) = ([-3000.0, 0.0, -40.0], [3000.0, 400.0, 0.0]);

/// Behind `WALL`, where the shots come from
const HIDDEN: V3 = [0.0, 150.0, 600.0];

/// Runs `seconds` with the player walking back from the shots, one shot from `HIDDEN` that passes
/// nobody of the room's members each second, the first at the player when `at_player` (a later one
/// would pass the member as he comes up to him). For each tick: how far
/// the first member has come back with him, and whether he crouched
fn walk_off(sim: &mut Sim, squad: &mut Squad, slot: usize, seconds: f32, at_player: bool) -> Vec<(f32, bool)> {
    let start = sim.players[slot].player.pos;
    let first = sim.time;
    let mut next = first;
    let mut out = Vec::new();
    for _ in 0..(seconds / crate::sim::TICK) as usize {
        let input = walk_to(sim, [-250.0, 0.0, -2500.0]);
        squad.tick(sim, HUMAN, input);
        if sim.time >= next {
            let end = if at_player && next == first { sim.eye(HUMAN) } else { [900.0, 150.0, 700.0] };
            next += 1.0;
            fire_from(sim, squad, HIDDEN, end);
        }
        out.push((start[2] - sim.players[slot].player.pos[2], sim.players[slot].player.crouched));
    }
    out
}

#[test]
fn unanswerable_a_man_with_no_line_looks_and_then_goes_on_with_what_he_did() {
    // A shot only heard, and one at the player he follows
    for at_player in [false, true] {
        let (mut sim, mut squad, slots) = walled(1, &[WALL]);
        let ran = walk_off(&mut sim, &mut squad, slots[0], 6.0, at_player);
        let at = |s: f32| ran[(s / crate::sim::TICK) as usize];
        // He holds the look first
        assert!(at(1.0).0 < 100.0, "at player {at_player}: off at once: {:?}", at(1.0));
        // and then goes with the player, the shots going on: new ones do not start the wait again
        assert!(at(5.9).0 > 600.0, "at player {at_player}: he stood: {:?} {:?}", at(3.0), at(5.9));
        let from = (ORIGIN_LOOK + 0.5) / crate::sim::TICK;
        assert!(ran[from as usize..].iter().all(|r| !r.1), "at player {at_player}: he crouched again");
        assert!(!squad.elite.as_ref().unwrap().answering_unseen(&sim), "the team still waits on his answer");
        let last = squad.events.iter().rev().find_map(|e| match e {
            AiEvent::Behaviour { slot, what, .. } if *slot == slots[0] => Some(*what),
            _ => None,
        });
        assert_ne!(last, Some("shooter"), "the record has him on the shooter still");
    }
}

#[test]
fn unanswerable_a_man_shot_at_himself_keeps_low_with_no_line() {
    let (mut sim, mut squad, slots) = walled(1, &[WALL]);
    let mut next = sim.time;
    let start = sim.players[slots[0]].player.pos;
    let mut low = 0;
    let ticks = (4.0 / crate::sim::TICK) as usize;
    for _ in 0..ticks {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if sim.time >= next {
            next += 1.0;
            fall(&mut sim.npcs[0]);
            volley_from(&sim, &mut squad, HIDDEN, &slots);
        }
        low += usize::from(sim.players[slots[0]].player.crouched);
    }
    assert!(low > ticks * 8 / 10, "{low} of {ticks}");
    assert!(flat(sim.players[slots[0]].player.pos, start) < 60.0);
}

#[test]
fn unanswerable_a_near_place_behind_something_is_stepped_round_not_at() {
    let (mut sim, squad, slots) = scene(1, on());
    let feet = [0.0, 0.0, -200.0];
    let origin = [0.0, 150.0, 200.0];
    sim.players[slots[0]].player = Player { on_ground: true, ..Player::new(feet) };
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-80.0, 0.0, -20.0], [80.0, 300.0, 20.0])]);
    let clear = |sim: &Sim, at: V3| {
        let eye = sim.eye_at(at, false, None, 0);
        crate::sim::squad::can_hit(sim, slots[0], eye, origin, None)
    };
    assert!(!clear(&sim, feet), "the scene has a line already");
    let goal = close_goal(&squad, &sim, slots[0], feet, origin).expect("a place with a line");
    assert!(clear(&sim, goal), "{goal:?} has no line");
    assert!(flat(goal, feet) <= CLOSE_STEP && goal[0].abs() > 80.0, "{goal:?}");
    // With the place shut in, no step has one
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([-12.0, 0.0, 188.0], [12.0, 300.0, 212.0])]);
    assert_eq!(close_goal(&squad, &sim, slots[0], feet, origin), None);
}
