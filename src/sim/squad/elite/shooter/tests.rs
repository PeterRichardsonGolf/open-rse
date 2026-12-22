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
    squad.set_ai(RainbowAi::Elite, 3);
    squad.set_switches(switches);
    (sim, squad, slots)
}

/// A shot of the unseen terrorist's from `ORIGIN` that passes the head of each of `at` and goes on
/// past him, given to the squad as the game's tick would give it
fn volley(sim: &Sim, squad: &mut Squad, at: &[usize]) {
    let events: Vec<Event> = at
        .iter()
        .map(|&slot| {
            let eye = sim.eye(slot);
            let on = unit3(sub(eye, ORIGIN));
            Event::CharacterShot { npc: 0, start: ORIGIN, end: [eye[0] + on[0] * 300.0, eye[1] + on[1] * 300.0, eye[2] + on[2] * 300.0] }
        })
        .collect();
    squad.elite_after_tick(sim, HUMAN, &events);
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
        squad.elite_after_tick(sim, HUMAN, &events);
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
