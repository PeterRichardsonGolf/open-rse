use super::super::tests::{HUMAN, level, room, run, stand, terrorist_at, walk_to};
use super::super::{Command, Member, Navigation, Order, POINT_ARRIVE, Squad, WAIT_WITHIN, alive, dist3, flat};
use super::*;
use crate::collision::Player;
use crate::net::bot::{horizontal, sub, yaw_of};
use crate::net::client::Frame;
use crate::sim::TICK;
use std::path::Path;

/// Every part of the elite brain off
fn every_switch_off() -> Switches {
    Switches::parse(&Switches::NAMES.join(",")).unwrap()
}

/// How far each living member is from the one it follows, the player first in the file
fn gaps(sim: &Sim, squad: &Squad, human: usize) -> Vec<f32> {
    let mut ahead = sim.players[human].player.pos;
    let mut out = Vec::new();
    for m in squad.members().iter().filter(|m| alive(sim, m.slot)) {
        let at = sim.players[m.slot].player.pos;
        out.push(flat(at, ahead));
        ahead = at;
    }
    out
}

/// rm05 with its terrorists, the player at its first spawn and three members at the next,
/// following on the level's grid
fn rm05_team() -> Option<(Sim, Squad)> {
    let (mut sim, spawns) = level("rm05")?;
    let mut squad = Squad::new(Some(Navigation::for_map(&sim, "data/map/rm05/rm05.map", None)));
    assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, 3).len(), 3);
    Some((sim, squad))
}

#[test]
fn routeentry_is_off_until_it_is_asked_for() {
    for list in ["", "cover", "routeentry"] {
        assert!(!Switches::parse(list).unwrap().routeentry, "{list:?}");
    }
    assert!(!Switches::default().routeentry);
    assert!(Switches::default().searchentry && Switches::default().alert && Switches::default().coverlead);
    let on = Switches::parse("+routeentry cover").unwrap();
    assert!(on.routeentry && !on.cover);
    assert!(Switches::parse("+flying").is_err());
}

#[test]
fn switches_parse_turns_the_named_parts_off_and_leaves_the_players_senses() {
    let s = Switches::parse("watch, cover").unwrap();
    assert_eq!(s, Switches { watch: false, cover: false, ..Switches::STARTING });
    let none = every_switch_off();
    assert!(none.player_senses);
    assert!(!(none.sight || none.hearing || none.targets || none.fire || none.watch || none.react || none.cover || none.reload || none.mate || none.lanes || none.roles || none.entries || none.shooter));
    assert_eq!(Switches::parse("").unwrap(), Switches::STARTING);
    assert!(Switches::parse("cover,flying").is_err());
    assert_eq!((RainbowAi::of("Elite"), RainbowAi::of("original"), RainbowAi::of("x")), (Some(RainbowAi::Elite), Some(RainbowAi::Original), None));
    assert_eq!(RainbowAi::Elite.name(), "elite");
}

#[test]
fn with_rainbow_ai_original_nothing_elite_is_built() {
    let Some((mut sim, mut squad)) = rm05_team() else { return };
    assert_eq!(squad.ai, RainbowAi::Original);
    run(&mut sim, &mut squad, 2.0, stand, |_, _| {});
    assert!(squad.elite_view().is_none());
    squad.set_ai(RainbowAi::Original, 7);
    run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
    assert!(squad.elite_view().is_none());
    assert!(squad.teams().all(|t| t.elite_view().is_none()));
    // The original asks nothing of the maps it does not keep
    assert!(squad.tactical().is_none());
}

#[test]
fn an_elite_team_with_every_switch_off_follows_and_kills_a_terrorist_in_view() {
    let Some((mut sim, _)) = level("rm05") else { return };
    let t = sim.npcs.iter().position(|n| n.mind.is_some()).expect("rm05 has terrorists");
    let (floor, at) = (sim.npcs[t].floor, sim.npcs[t].pos);
    sim.npcs = vec![sim.npcs[t].clone()];
    // A place with a clear view of it, some way off
    let aim = [at[0], floor + 0.65 * sim.world.params().body_height(false), at[2]];
    let spot = (0..24).flat_map(|a| [250.0, 400.0, 600.0].map(|r| (a as f32 * 15.0, r))).find_map(|(deg, reach)| {
        let way = horizontal(deg);
        let (x, z) = (at[0] + way[0] * reach, at[2] + way[2] * reach);
        let y = sim.world.ground_at(x, z, floor + 45.0).filter(|y| (y - floor).abs() < 45.0)?;
        let spot = [x, y, z];
        let eye = [x, y + 165.0, z];
        (sim.world.wall_clearance(&Player::new(spot)) >= 0.0 && sim.bot_sight_reach(eye, aim) >= dist3(eye, aim) - 30.0).then_some(spot)
    });
    let Some(spot) = spot else { panic!("no clear view of the terrorist at {at:?}") };
    sim.players[HUMAN].player = Player::new(spot);
    let mut toward = Input { run: true, ..Input::default() };
    toward.set_look(yaw_of(sub(aim, sim.eye(HUMAN))), 0.0);
    sim.players[HUMAN].look = (toward.yaw, toward.pitch);
    let map = "data/map/rm05/rm05.map";
    let mut squad = Squad::new(Some(Navigation::for_map(&sim, map, None)));
    assert_eq!(squad.enlist(&mut sim, HUMAN, &[], 1).len(), 1);
    squad.set_ai(RainbowAi::Elite, 11);
    squad.switches = every_switch_off();
    let member = squad.members()[0].slot;
    for _ in 0..(10.0 / TICK) as usize {
        squad.tick(&mut sim, HUMAN, toward);
        if sim.npcs[0].health.is_dead() {
            break;
        }
    }
    println!("elite, every part off: the terrorist down by t={:.1} s", sim.time);
    assert!(sim.npcs[0].health.is_dead(), "the terrorist stands, hp {}", sim.npcs[0].health.hp);
    assert!(sim.players[member].kills >= 1);
    assert!(squad.elite_view().is_some_and(|e| e.minds().len() == 1));

    // Then the player walks the level as a bot does, and the member keeps up
    let nav = Navigation::for_map(&sim, map, None);
    let mut driver = crate::net::bot::Bot::new(crate::net::bot::Skill::normal(), 5);
    let (mut far, mut frames) = (0usize, 0usize);
    let start = sim.time;
    for _ in 0..(60.0 / TICK) as usize {
        let input = driver.think(&sim, Some(&nav), HUMAN, &Frame::default(), crate::net::round::RoundState::default());
        squad.tick(&mut sim, HUMAN, input);
        if sim.time - start < 6.0 {
            continue;
        }
        frames += 1;
        far += usize::from(gaps(&sim, &squad, HUMAN).iter().any(|&d| d > 800.0));
    }
    println!("elite follow: {far}/{frames} frames with the member over 800 behind");
    assert!((far as f32) < frames as f32 * 0.15, "{far} of {frames} frames with the member over 800 behind");
}

#[test]
fn set_ai_every_frame_keeps_the_elite_state() {
    let (mut sim, mut squad) = room(2);
    squad.set_ai(RainbowAi::Elite, 9);
    assert_eq!(squad.elite_view().map(EliteState::built_at), Some(0));
    for _ in 0..60 {
        squad.set_ai(RainbowAi::Elite, 9);
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
    }
    let e = squad.elite_view().expect("the elite state");
    assert_eq!(e.built_at(), 0, "it was built again");
    assert_eq!(e.minds().len(), 2);
    let held: Vec<Option<Held>> = e.minds().iter().map(|m| m.held).collect();
    squad.set_ai(RainbowAi::Elite, 9);
    let e = squad.elite_view().expect("the elite state");
    assert_eq!((e.built_at(), e.minds().iter().map(|m| m.held).collect::<Vec<_>>()), (0, held));
    // Turned back to the original, it is dropped; turned elite again, it is new
    squad.set_ai(RainbowAi::Original, 9);
    assert!(squad.elite_view().is_none());
    squad.set_ai(RainbowAi::Elite, 9);
    assert_eq!(squad.elite_view().map(EliteState::built_at), Some(60));
}

#[test]
fn sim_sight_follows_the_missions_sight_and_falls_back_to_the_default() {
    let demo = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
    let default = crate::mission::Setting::default().sight;
    assert_eq!(demo.sight, default);
    // A mission whose file sets a sight of its own (the second Black Thorn level sets a longer
    // one), and another level's
    for (name, own) in [("bt02", true), ("rm05", false)] {
        let map = format!("data/map/{name}/{name}.map");
        if !Path::new(&map).exists() {
            continue;
        }
        let mission = crate::mission::find(Path::new(&map), crate::mission::Difficulty::Medium).expect("the level's mission");
        let setup = crate::net::proto::Setup { map: map.clone(), mission: Some(mission.display().to_string()), respawn: false, ..crate::net::lab::demo_setup() };
        let sim = crate::net::setup::build_sim(&setup).unwrap();
        assert_eq!(sim.sight, crate::mission::max_los(&mission), "{name}");
        if own {
            assert_ne!(sim.sight, default, "{name}'s mission sets a sight of its own");
        }
    }
}

#[test]
fn different_seeds_give_different_jitter() {
    let draws: Vec<f32> = (0..40u64).map(|seed| jitter(seed, 2, 300, 0x51)).collect();
    for (i, a) in draws.iter().enumerate() {
        for b in &draws[i + 1..] {
            assert_ne!(a, b, "{draws:?}");
        }
    }
    // The same seed, slot, tick and kind always draw the same
    assert_eq!(jitter(7, 2, 300, 0x51), jitter(7, 2, 300, 0x51));
}

#[test]
fn elite_is_deterministic() {
    let Some((mut a_sim, mut a)) = rm05_team() else { return };
    let (mut b_sim, mut b) = rm05_team().unwrap();
    a.set_ai(RainbowAi::Elite, 42);
    b.set_ai(RainbowAi::Elite, 42);
    let map = "data/map/rm05/rm05.map";
    let (a_nav, b_nav) = (Navigation::for_map(&a_sim, map, None), Navigation::for_map(&b_sim, map, None));
    let mut a_driver = crate::net::bot::Bot::new(crate::net::bot::Skill::normal(), 5);
    let mut b_driver = crate::net::bot::Bot::new(crate::net::bot::Skill::normal(), 5);
    assert_eq!(a_sim.checksum(), b_sim.checksum());
    for tick in 0..1800 {
        let input = a_driver.think(&a_sim, Some(&a_nav), HUMAN, &Frame::default(), crate::net::round::RoundState::default());
        a.tick(&mut a_sim, HUMAN, input);
        let input = b_driver.think(&b_sim, Some(&b_nav), HUMAN, &Frame::default(), crate::net::round::RoundState::default());
        b.tick(&mut b_sim, HUMAN, input);
        assert_eq!(a_sim.checksum(), b_sim.checksum(), "tick {tick}");
        assert_eq!(a.inputs, b.inputs, "tick {tick}");
    }
}

#[test]
fn under_elite_hold_regroup_and_go_still_work() {
    let (mut sim, mut squad) = room(3);
    squad.set_ai(RainbowAi::Elite, 3);
    run(&mut sim, &mut squad, 3.0, stand, |_, _| {});
    assert_eq!(squad.command(&mut sim, HUMAN, Command::Hold), "Team holds");
    let at: Vec<V3> = squad.members().iter().map(|m| sim.players[m.slot].player.pos).collect();
    run(&mut sim, &mut squad, 5.0, |sim| walk_to(sim, [0.0, 0.0, 300.0]), |_, _| {});
    for (m, before) in squad.members().iter().zip(&at) {
        assert!(flat(sim.players[m.slot].player.pos, *before) < 60.0, "member {} left its place", m.slot);
    }
    assert_eq!(squad.command(&mut sim, HUMAN, Command::Regroup), "Fall in");
    assert_eq!(squad.order(), Order::Follow);
    run(&mut sim, &mut squad, 8.0, stand, |_, _| {});
    let g = gaps(&sim, &squad, HUMAN);
    assert!(g.iter().all(|&g| g <= WAIT_WITHIN + 30.0), "{g:?}");

    // Go: the first goes to the point looked at and holds there, the rest behind it
    let mut east = Input { run: true, ..Input::default() };
    east.set_look(270.0, 0.0);
    squad.tick(&mut sim, HUMAN, east);
    assert_eq!(squad.command(&mut sim, HUMAN, Command::Go), "Moving out");
    let Order::Go { point, reached: false } = squad.order() else { panic!("{:?}", squad.order()) };
    run(&mut sim, &mut squad, 15.0, |_| east, |_, _| {});
    let first = squad.members()[0].slot;
    assert!(flat(sim.players[first].player.pos, point) <= POINT_ARRIVE + 30.0, "{:?}", sim.players[first].player.pos);
    assert_eq!(squad.order(), Order::Go { point, reached: true });
    let held = sim.players[first].player.pos;
    run(&mut sim, &mut squad, 4.0, |_| east, |_, _| {});
    assert!(flat(sim.players[first].player.pos, held) < 30.0, "it did not hold");
    let behind: Vec<f32> = squad.members()[1..].iter().zip(squad.members()).map(|(m, ahead)| flat(sim.players[m.slot].player.pos, sim.players[ahead.slot].player.pos)).collect();
    assert!(behind.iter().all(|&g| g <= WAIT_WITHIN + 30.0), "{behind:?}");
}

#[test]
fn a_takeover_under_elite_drives_the_new_member_and_frees_the_human() {
    let (mut sim, mut squad) = room(3);
    sim.npcs.push(terrorist_at([-200.0, 0.0, 300.0]));
    squad.set_ai(RainbowAi::Elite, 5);
    let sharp = crate::sim::brain::skill::Stats { assault: 100.0, self_control: 100.0, ..Default::default() };
    squad.set_stats(HUMAN, sharp);
    run(&mut sim, &mut squad, 1.5, stand, |_, _| {});
    let contacts = squad.sightings().map_or(0, |s| s.contacts().len());
    assert!(contacts > 0, "the team saw the terrorist");
    // The player falls, and the next member takes over
    sim.players[HUMAN].hp = 0.0;
    let to = squad.hand_over(&mut sim, HUMAN).expect("a member takes over");
    let mut walk = Input { run: true, forward: true, ..Input::default() };
    walk.set_look(90.0, 0.0);
    squad.tick(&mut sim, to, walk);
    let e = squad.elite_view().expect("the elite state");
    let slots: Vec<usize> = e.minds().iter().map(|m| m.slot).collect();
    assert!(!slots.contains(&to), "the member taken over is still driven: {slots:?}");
    let old = e.minds().iter().find(|m| m.slot == HUMAN).expect("the player's old body has a mind");
    assert_eq!(old.skill, crate::sim::brain::skill::skill_of(&sharp));
    assert!(e.minds().iter().filter(|m| m.slot != HUMAN).all(|m| m.skill == crate::sim::brain::skill::skill_of(&Default::default())));
    assert_eq!(squad.inputs[to], walk, "the player's input is the player's own");
    assert_eq!(squad.sightings().map_or(0, |s| s.contacts().len()), contacts, "the team's contacts survive");
    // The members who stand are still driven
    let others: Vec<&Member> = squad.members().iter().filter(|m| alive(&sim, m.slot)).collect();
    assert!(!others.is_empty() && others.iter().all(|m| slots.contains(&m.slot)));
}

// The elite team's own protections (no harm to friends, no flash) are the AI's, not the man's: the
// player who takes a member over plays by the player's rules, and the body left behind gets them
#[test]
fn a_member_taken_over_loses_the_elite_protections_and_the_freed_body_gets_them() {
    let (mut sim, mut squad) = room(3);
    squad.set_ai(RainbowAi::Elite, 5);
    run(&mut sim, &mut squad, 0.2, stand, |_, _| {});
    let marks = |sim: &Sim, slot: usize| { let p = &sim.players[slot]; [p.passes_friends, p.flash_proof, p.ai_played] };
    assert_eq!(marks(&sim, HUMAN), [false; 3]);
    let all: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
    assert!(all.iter().all(|&slot| marks(&sim, slot) == [true; 3]));
    let to = squad.switch(&mut sim, HUMAN).expect("the next member");
    squad.tick(&mut sim, to, Input::default());
    assert_eq!(marks(&sim, to), [false; 3], "the man the player plays now");
    assert_eq!(marks(&sim, HUMAN), [true; 3], "the body the AI plays now");
}

// A report: on recon, the teammate stood over the player he followed, the terrorist who had killed
// him in plain view, and never fired. The player is one of the team: shots at him are shots at it.
#[test]
fn a_recon_team_returns_fire_when_the_player_it_follows_is_shot_or_killed() {
    for ai in [RainbowAi::Elite, RainbowAi::Original] {
        for left in [40.0, 0.0] {
            let (mut sim, mut squad) = room(1);
            squad.set_ai(ai, 5);
            squad.team.mode = crate::plan::RoeMode::Recon;
            let slot = squad.members()[0].slot;
            let mut t = terrorist_at([0.0, 0.0, 500.0]);
            t.mind.as_mut().unwrap().sight = 0.0;
            t.health.hp = 1.0e6;
            sim.npcs.push(t);
            let mut shots = |sim: &mut Sim, squad: &mut Squad, secs: f32| {
                let mut n = 0;
                for _ in 0..(secs / TICK) as usize {
                    let input = stand(sim);
                    n += squad.tick(sim, HUMAN, input).iter().filter(|e| matches!(e, crate::sim::Event::Shot { player, .. } if *player == slot)).count();
                }
                n
            };
            assert_eq!(shots(&mut sim, &mut squad, 4.0), 0, "{ai:?}: not fired upon");
            assert!(squad.members()[0].target().is_some(), "{ai:?}: he has it in sight");
            sim.players[HUMAN].hp = left;
            assert!(shots(&mut sim, &mut squad, 3.0) > 0, "{ai:?}: the player is down to {left} and he does not fire");
        }
    }
}

#[test]
fn elite_on_a_level_without_a_grid_still_fights_and_follows() {
    let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
    sim.respawn = false;
    sim.god = true;
    assert_eq!(sim.add_player(crate::demo::player_spawns(1)[0]), Some(HUMAN));
    let mut squad = Squad::new(None);
    let spawns = crate::demo::player_spawns(crate::sim::MAX_PLAYERS);
    assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, 2).len(), 2);
    squad.set_ai(RainbowAi::Elite, 1);
    // The demo room's characters have no bodies to hit: the members turn to it and fire
    sim.npcs.push(terrorist_at([-200.0, 0.0, 300.0]));
    let slots: Vec<usize> = squad.members().iter().map(|m| m.slot).collect();
    let mut fired = vec![false; slots.len()];
    for _ in 0..(4.0 / TICK) as usize {
        let input = stand(&sim);
        for e in squad.tick(&mut sim, HUMAN, input) {
            if let crate::sim::Event::Shot { player, .. } = e {
                if let Some(k) = slots.iter().position(|&s| s == player) {
                    fired[k] = true;
                }
            }
        }
    }
    assert!(squad.members().iter().all(|m| m.target() == Some(0)), "{:?}", squad.members().iter().map(Member::target).collect::<Vec<_>>());
    assert_eq!(fired, vec![true; slots.len()], "each fires at what it sees");
    assert!(squad.tactical().is_none());
    sim.npcs.clear();
    // Then the player walks round the room, and the file keeps up
    let route = [[-300.0, 0.0, -300.0], [300.0, 0.0, -300.0], [300.0, 0.0, 300.0], [-300.0, 0.0, 300.0]];
    let mut leg = 0;
    let mut worst = 0.0f32;
    run(&mut sim, &mut squad, 12.0, |sim| {
        while leg < route.len() && flat(sim.players[HUMAN].player.pos, route[leg]) < 60.0 {
            leg += 1;
        }
        if leg < route.len() { walk_to(sim, route[leg]) } else { stand(sim) }
    }, |sim, squad| {
        if sim.time > 12.0 {
            worst = worst.max(gaps(sim, squad, HUMAN).into_iter().fold(0.0, f32::max));
        }
    });
    assert!(worst < 600.0, "a member fell {worst} behind the one it follows");
    run(&mut sim, &mut squad, 6.0, stand, |_, _| {});
    let g = gaps(&sim, &squad, HUMAN);
    assert!(g.iter().all(|&g| g <= WAIT_WITHIN + 30.0), "{g:?}");
}

#[test]
fn known_threats_come_from_the_teams_record_and_none_without_one() {
    let (mut sim, mut squad) = room(2);
    let slot = squad.members()[0].slot;
    assert!(known_threats(&squad, slot, sim.time).is_empty());
    sim.npcs.push(terrorist_at([-200.0, 0.0, 300.0]));
    squad.set_ai(RainbowAi::Elite, 2);
    run(&mut sim, &mut squad, 1.5, stand, |_, _| {});
    let known = known_threats(&squad, slot, sim.time);
    assert!(!known.is_empty() && known.iter().all(|k| k.age >= 0.0), "{known:?}");
}

/// An elite member's door aim reaches the door once the elite switch frees the doors, through the
/// rules a frame applies; under the original it is refused, and turning back drops it
#[test]
fn an_elite_door_aim_reaches_the_doors_state() {
    let door = crate::door::Door {
        name: "d".into(), model: "d".into(), model_index: 0, origin: [0.0, 0.0, -200.0],
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        motion: crate::door::Motion::Swing { angle: std::f32::consts::FRAC_PI_2 },
        seconds: 0.5, open_sound: "none".into(), close_sound: "none".into(), portal: None, rooms: vec![], center_local: [0.0, 100.0, 50.0], thin_axis: 0,
        ray_body: crate::door::RayBody::Box, resistance: 0.0, attachments: Vec::new(), start_locked: false, auto: false, anim: None, loop_sound: String::new(),
        leaf: Default::default(),
    };
    let mut sim = crate::net::setup::build_sim(&crate::net::lab::demo_setup()).unwrap();
    sim.doors.push(door.clone());
    sim.door_states.push(crate::door::DoorState::default());
    let slot = sim.add_player([0.0, 0.0, -350.0]).unwrap();
    let (eye, at) = (sim.eye(slot), door.center(0.0));
    let d = crate::util::unit3([at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]]);
    let look = (crate::sim::quantize((-d[0]).atan2(d[2]).to_degrees()), crate::sim::quantize(d[1].asin().to_degrees()));
    sim.players[slot].look = look;
    let input = Input { yaw: look.0, pitch: look.1, ..Input::default() };
    let frame = |sim: &mut Sim, squad: &Squad| crate::recording::Rules { free_doors: squad.frees_doors(), ..Default::default() }.apply(sim);

    let mut squad = Squad::new(None);
    frame(&mut sim, &squad);
    assert!(!sim.free_doors);
    aim_door(&mut sim, slot, 0, 0.25);
    assert_eq!(sim.door_states[0].aim, None);

    squad.set_ai(RainbowAi::Elite, 7);
    frame(&mut sim, &squad);
    assert!(sim.free_doors);
    aim_door(&mut sim, slot, 0, 0.25);
    assert_eq!(sim.door_states[0].aim, Some(0.25));
    for _ in 0..60 {
        sim.tick(&[input], TICK);
    }
    assert_eq!(sim.door_states[0].open, 0.25);

    squad.set_ai(RainbowAi::Original, 7);
    frame(&mut sim, &squad);
    sim.tick(&[input], TICK);
    assert_eq!(sim.door_states[0].aim, None);
}

/// Turning the setting off in the middle of a mission gives the team back to the original's bot:
/// the elite state is gone, the planner is back to its own pace, no door stays aimed, and the
/// team goes on following the player
#[test]
fn turning_elite_off_mid_mission_hands_back_to_the_original() {
    let Some((mut sim, mut squad)) = rm05_team() else { return };
    let frame = |sim: &mut Sim, squad: &Squad| crate::recording::Rules { rainbow_ai_elite: squad.frees_doors(), ..Default::default() }.apply(sim);
    squad.set_ai(RainbowAi::Elite, 7);
    for _ in 0..600 {
        frame(&mut sim, &squad);
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
    }
    assert!(squad.elite_view().is_some());
    assert!(sim.free_doors);
    assert_eq!(squad.planner.per_tick.body_checks, ELITE_WORK.body_checks);

    squad.set_ai(RainbowAi::Original, 7);
    frame(&mut sim, &squad);
    assert!(squad.elite_view().is_none() && squad.teams().all(|t| t.elite_view().is_none()));
    assert!(!sim.free_doors);
    assert_eq!(squad.planner.per_tick.body_checks, crate::sim::tactical::planner::WORK_PER_TICK.body_checks);
    for _ in 0..600 {
        frame(&mut sim, &squad);
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        assert!(squad.elite_view().is_none());
    }
    assert!(sim.door_states.iter().all(|d| d.aim.is_none()), "a door is still held part open");
    let far = gaps(&sim, &squad, HUMAN).into_iter().fold(0.0f32, f32::max);
    assert!(far < 1000.0, "a member is {far} from the one he follows");
}

/// A report: the team kept throwing frags until it had none left. A grenade left in a member's
/// hand with no step of the team's throwing it (a room order's frag called off) is put away: the
/// trigger he pulls at a terrorist he sees fires the gun, and no grenade leaves his hand.
#[test]
fn a_grenade_left_in_hand_is_put_away_and_never_thrown_at_a_target() {
    let (mut sim, mut squad) = room(1);
    squad.set_ai(RainbowAi::Elite, 3);
    let slot = squad.members()[0].slot;
    sim.equip(slot, &[(std::rc::Rc::new(crate::equipment::GrenadeDef::frag()), 3)]);
    sim.players[slot].equipped_grenade = true;
    sim.npcs.push(terrorist_at([-200.0, 0.0, 300.0]));
    let (mut thrown, mut fired, mut stowed) = (0, false, None);
    for _ in 0..(8.0 / TICK) as usize {
        let had = sim.players[slot].grenades_left;
        let input = stand(&sim);
        for e in squad.tick(&mut sim, HUMAN, input) {
            fired |= matches!(e, crate::sim::Event::Shot { player, .. } if player == slot);
        }
        thrown += usize::from(sim.players[slot].grenades_left < had);
        if stowed.is_none() && !sim.players[slot].equipped_grenade {
            stowed = Some(sim.time);
        }
    }
    println!("thrown {thrown}, fired {fired}, put away at {stowed:?}, target {:?}", squad.members()[0].target());
    assert_eq!(squad.members()[0].target(), Some(0), "the member fights the terrorist");
    assert_eq!(thrown, 0, "a grenade no step asked for was thrown");
    assert!(stowed.is_some_and(|t| t <= 0.5), "the grenade stayed in hand: put away at {stowed:?}");
    assert!(fired, "he fires his gun at the terrorist");
}

/// The owner's CL08 game (medium, 2026-12-12): the player and one member on the open ground by
/// the hangar wall, a terrorist in the house across the way (about 31 m) shooting at the player
/// through its window. The places are the game's own at the moment the member first saw him. With
/// `walk` the player walks toward the house, as in the game; else he stands. Returns when
/// the member first had the terrorist as his target, when he first fired at him, and his legs'
/// behaviours as they changed. None without the game's data.
fn cl08_by_the_hangar(walk: bool, seconds: f32) -> Option<(Option<f32>, Option<f32>, Vec<String>)> {
    const PLAYER: V3 = [45329.0, 32767.0, 43028.0];
    const MEMBER: V3 = [45195.0, 32767.0, 43097.0];
    const SHOOTER: V3 = [47164.0, 32817.0, 40402.0];
    let (mut sim, _) = level("cl08")?;
    let kit = crate::weapon::read_kit(Path::new("data/kit"), &[("pw_car15.wpn".to_string(), 5)]);
    if kit.is_empty() {
        return None;
    }
    sim.rules = None;
    // The rules a game played alone goes by, with the owner's settings (modern handling, the
    // team's room entries, leaning on the move)
    let off: [String; 0] = [];
    use crate::recording as r;
    crate::recording::Rules {
        climb: true, lean_move: true, smoke_cloud: true, corpse_settle: true, corpse_clear: true, room_entry: true, modern_handling: true, player_bodies: true,
        ladder_run: true, smart_aim: true, terrorist_doors: true, fear_and_stealth: true, team_search: true, ladder_walls: r::live_ladder_walls(&off),
        plan_execution: r::live_plan_execution(&off), aim_at_seen_part: r::live_aim_at_seen_part(&off), difficulty_skills: r::live_difficulty_skills(&off),
        armour_damage: r::live_armour_damage(&off), heard_look: r::live_heard_look(&off), steady_follow: r::live_steady_follow(&off),
        smooth_turns: r::live_smooth_turns(&off), rooms_fully_seen: r::live_rooms_fully_seen(&off), walk_by_route: r::live_smooth_turns(&off),
        search_mend: r::live_search_mend(&off), ordered_search: r::live_ordered_search(&off), safe_put_back: r::live_safe_put_back(&off),
        terrorist_barks: r::live_terrorist_barks(), contact_return_fire: r::live_contact_return_fire(&off), original_hearing: r::live_original_hearing(&off),
        heard_reaction: r::live_heard_reaction(&off), original_terrorists: r::live_original_terrorists(&off), fear_reactions: r::live_fear_reactions(&off),
        operative_sight: r::live_operative_sight(&off), room_starts: r::live_room_starts(&off), node_height_starts: r::live_node_height_starts(&off),
        original_slopes: r::live_original_slopes(), thrown_collision: true, rainbow_ai_elite: true, original_brain: true,
        ..crate::recording::Rules::default()
    }
    .apply(&mut sim);
    // The terrorist only has to shoot at the player from where the game had him: our own
    // terrorists do so at once, where under the original's rules this one (not the game's own,
    // whose orders and state are not in the scene) does not. The member then aims with the
    // player's skill rather than his stats' (no stats are set here either way).
    sim.original_terrorists = false;
    sim.original_brain = false;
    sim.god = true;
    let near = sim.npcs.iter().enumerate().filter(|(_, n)| n.mind.is_some()).min_by(|a, b| flat(a.1.pos, SHOOTER).total_cmp(&flat(b.1.pos, SHOOTER)))?.0;
    let mut shooter = sim.npcs[near].clone();
    // Where the game had him, standing on the house's floor
    let up = shooter.pos[1] - shooter.floor;
    shooter.floor = sim.world.ground_at(SHOOTER[0], SHOOTER[2], SHOOTER[1] + 100.0)?;
    shooter.pos = [SHOOTER[0], shooter.floor + up, SHOOTER[2]];
    shooter.stance = Some(crate::mission::Stance::Stand);
    // Facing the player, as he was once the player's shots had him turn to them
    shooter.yaw = (PLAYER[0] - SHOOTER[0]).atan2(PLAYER[2] - SHOOTER[2]).to_degrees();
    if let Some(m) = shooter.mind.as_mut() {
        // Alert and aware: the player's shots at the house had raised them all
        m.alertness = crate::mission::Alertness::Alert;
        m.awareness = 2;
        m.heard_gunfire = true;
        m.path.clear();
    }
    sim.npcs = vec![shooter];
    let floor = sim.world.ground_at(PLAYER[0], PLAYER[2], PLAYER[1] + 100.0)?;
    sim.players[HUMAN].player = Player::new([PLAYER[0], floor, PLAYER[2]]);
    sim.arm(HUMAN, &kit);
    let mut squad = Squad::new(Some(Navigation::for_map(&sim, "data/map/cl08/cl08.map", None)));
    let slots = squad.enlist_at(&mut sim, HUMAN, &[MEMBER], 1);
    assert_eq!(slots.len(), 1);
    let slot = slots[0];
    sim.arm(slot, &kit);
    squad.tactical_on = true;
    squad.set_ai(RainbowAi::Elite, 7);
    let aim_at = |sim: &Sim| {
        let feet = sim.players[HUMAN].player.pos;
        let mut input = Input { forward: walk, run: false, ..Input::default() };
        input.set_look(yaw_of(sub(SHOOTER, feet)), 0.0);
        input
    };
    run(&mut sim, &mut squad, TICK, aim_at, |_, _| {});
    let st = squad.tactical.as_mut().expect("elite keeps the maps");
    let grid = st.nav.clone();
    st.cover.scan_all(&sim.world, &grid.grid);
    let start = sim.time;
    let (mut targeted, mut fired, mut his) = (None, None, Vec::new());
    while sim.time - start < seconds {
        let input = aim_at(&sim);
        for e in squad.tick(&mut sim, HUMAN, input) {
            if matches!(e, crate::sim::Event::Shot { player, .. } if player == slot) {
                fired.get_or_insert(sim.time - start);
            }
            if matches!(e, crate::sim::Event::CharacterShot { .. }) {
                his.push(format!("{:.2}", sim.time - start));
            }
        }
        if squad.members()[0].target().is_some() {
            targeted.get_or_insert(sim.time - start);
        }
    }
    let legs: Vec<String> = squad
        .events
        .iter()
        .filter_map(|e| match e {
            AiEvent::Behaviour { t, slot: s, what } if *s == slot => Some(format!("{:.2} {what}", t - start)),
            _ => None,
        })
        .collect();
    println!("cl08 by the hangar (walk {walk}): target from {targeted:?}, first shot {fired:?}, legs {legs:?}; his shots {his:?}; the terrorist at {:?}, player {:?}, member {:?}", sim.npcs[0].pos, sim.players[HUMAN].player.pos, sim.players[slot].player.pos);
    Some((targeted, fired, legs))
}

// In the game the member saw the terrorist with the player in his line of fire, held, and stepped
// aside away from the player: behind the corner of the hangar wall, where no shot reached the
// terrorist. He lost him, came back into the open, and again; his legs went follow, take cover,
// follow. Stepping aside now keeps a shot (else he steps the other way), and a member who fights a
// terrorist shooting at another operative takes only cover he can fire from: from cover that hid
// him all ways he fired no more either.
#[test]
fn on_cl08_a_member_who_sees_the_terrorist_shooting_the_player_fires_back() {
    for walk in [false, true] {
        let Some((targeted, fired, legs)) = cl08_by_the_hangar(walk, 8.0) else { return };
        // Behind a player who stands, he does not go out to find the shooter (`shooter`): from his
        // place he has no view of him, and answers the shots' place
        let Some(t) = targeted else {
            assert!(!walk && legs.iter().any(|l| l.ends_with("shooter")), "walk {walk}: no target, legs {legs:?}");
            continue;
        };
        assert!(fired.is_some_and(|f| f - t <= 3.0), "walk {walk}: target from {t:.2} s, first shot {fired:?}");
    }
}

// The team's pace (`Sim::team_pace`) holds an elite man only while he keeps his place in the file
#[test]
fn an_elite_man_on_a_move_of_his_own_is_not_held_to_the_teams_pace() {
    assert!(!Decision::default().moves_on_his_own());
    for legs in Behaviour::ALL.into_iter().filter(|&l| l != Behaviour::Follow) {
        assert!(Decision { legs, ..Decision::default() }.moves_on_his_own(), "{legs:?}");
    }
    assert!(Decision { aside: true, ..Decision::default() }.moves_on_his_own());
    assert!(Decision { strafe: true, ..Decision::default() }.moves_on_his_own());
}

#[test]
fn a_man_at_29_and_a_half_from_his_cover_is_not_stepped_out_of_it() {
    let model = "data/character/team_hrt/blue_M_a.CRP";
    let Some(chars) = crate::sim::characters::Characters::load(std::path::Path::new(model), "up_none_cyc") else {
        eprintln!("SKIPPED: {model} is not there or cannot be read");
        return;
    };
    let (mut sim, mut squad) = crate::sim::squad::tests::room(1);
    sim.characters = Some(chars);
    squad.set_ai(RainbowAi::Elite, 7);
    let slot = squad.members()[0].slot;
    for _ in 0..60 {
        let input = crate::sim::squad::tests::stand(&sim);
        squad.tick(&mut sim, crate::sim::squad::tests::HUMAN, input);
    }
    let feet = sim.players[slot].player.pos;
    let man = sim.living(crate::sim::Actor::Player(slot)).unwrap();
    // The way some of him, or his muzzle, reaches farthest: the wall goes there, outside the room his
    // body takes, so that nothing but the step back would move him
    let out = |p: &[f32; 3], (x, z): (f32, f32)| (p[0] - feet[0]) * x + (p[2] - feet[2]) * z;
    let (far, (x, z)) = [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)].iter()
        .flat_map(|&d| man.points.iter().chain(&man.muzzle).map(move |p| (out(p, d), d)))
        .max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
    let near = far - 5.0;
    assert!(near > sim.world.params().radius + 1.0, "he reaches {far} only");
    let (cx, cz) = (feet[0] + x * (near + 1.0), feet[2] + z * (near + 1.0));
    let (wx, wz) = (if x == 0.0 { 100.0 } else { 1.0 }, if z == 0.0 { 100.0 } else { 1.0 });
    sim.world = crate::collision::CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([cx - wx, 0.0, cz - wz], [cx + wx, 300.0, cz + wz])]);
    squad.test_cover_spot(0, [feet[0] + x * 29.5, feet[1], feet[2] + z * 29.5]);
    squad.tell_sent(&mut sim);
    sim.body_clearance = true;
    for _ in 0..(10.0 / TICK) as usize {
        sim.tick(&vec![crate::sim::Input::default(); sim.players.len()], TICK);
    }
    assert!(squad.test_at_cover(&sim, 0), "out of his cover: {:?} from {feet:?}", sim.players[slot].player.pos);
    let moved = crate::net::bot::sub(sim.players[slot].player.pos, feet);
    assert!(moved[0].hypot(moved[2]) < 0.5, "{:?} from {feet:?}", sim.players[slot].player.pos);
}

#[test]
fn a_servers_teams_think_as_the_commanders_saved_settings_say() {
    let of = |saved: &'static [(&str, &str)]| TeamSettings::from_saved(move |name| saved.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string()));
    assert_eq!(of(&[]), TeamSettings::starting(RainbowAi::Original, Switches { player_senses: false, ..Switches::STARTING }), "with none saved, as a game starts");
    let elite = of(&[("rainbow_ai", "elite"), ("elite_off", "push"), ("team_wait_arcs", "1"), ("team_walk_through", "0")]);
    assert_eq!(elite.ai, RainbowAi::Elite);
    assert!(!elite.switches.push && elite.switches.searchentry && elite.wait_arcs && !elite.walk_through);
    // A value nobody can read is as if it were not saved
    assert_eq!(of(&[("rainbow_ai", "nobody"), ("elite_off", "nothing_like_it")]), of(&[]));
}

/// One elite man with a terrorist who cannot see him in front of him, the player beside, and the
/// game begun as a live one is: the man, and his rounds at the start
fn waiting_with_one_in_view(switches: Switches) -> (Sim, Squad, usize, u32) {
    let (mut sim, mut squad) = room(1);
    let slot = squad.members()[0].slot;
    sim.players[slot].player = Player::new([0.0, 0.0, -300.0]);
    sim.players[HUMAN].player = Player::new([-200.0, 0.0, -400.0]);
    let mut npc = crate::sim::squad::tests::terrorist_at([0.0, 0.0, 200.0]);
    npc.mind.as_mut().unwrap().fire = Some(crate::weapon::Mode::Safety);
    npc.mind.as_mut().unwrap().sight = 1.0;
    // He stands on however often he is hit, so that the man goes on firing
    npc.health.hp = f32::MAX;
    sim.npcs = vec![npc];
    squad.set_ai(RainbowAi::Elite, 3);
    squad.set_switches(switches);
    squad.order = crate::sim::squad::Order::Hold;
    squad.hold_for_players();
    let rounds = sim.players[slot].ammo;
    (sim, squad, slot, rounds)
}

fn fired_within(sim: &mut Sim, squad: &mut Squad, slot: usize, rounds: u32, seconds: f32, who: impl Fn(&Sim) -> Input) -> bool {
    for _ in 0..(seconds / TICK) as usize {
        let input = who(sim);
        squad.tick(sim, HUMAN, input);
        if sim.players[slot].ammo < rounds {
            return true;
        }
    }
    false
}

#[test]
fn an_elite_man_holds_his_fire_until_the_player_moves() {
    let (mut sim, mut squad, slot, rounds) = waiting_with_one_in_view(Switches::default());
    assert!(!fired_within(&mut sim, &mut squad, slot, rounds, 5.0, stand), "fired before the player was ready");
    let step = |sim: &Sim| Input { back: true, ..stand(sim) };
    assert!(fired_within(&mut sim, &mut squad, slot, rounds, 3.0, step), "still holding after the player moved");
}

#[test]
fn an_elite_man_holds_no_fire_with_the_part_off() {
    let (mut sim, mut squad, slot, rounds) = waiting_with_one_in_view(Switches { holdstart: false, ..Switches::default() });
    assert!(fired_within(&mut sim, &mut squad, slot, rounds, 5.0, stand));
}

#[test]
fn a_man_hit_ends_the_wait() {
    let (mut sim, mut squad, slot, rounds) = waiting_with_one_in_view(Switches::default());
    assert!(!fired_within(&mut sim, &mut squad, slot, rounds, 2.0, stand));
    sim.god = false;
    sim.players[slot].hp -= 1.0;
    assert!(fired_within(&mut sim, &mut squad, slot, rounds, 3.0, stand), "a man was hit and the team still holds");
}

#[test]
fn a_terrorist_who_fires_at_the_team_ends_the_wait() {
    let (mut sim, mut squad, slot, rounds) = waiting_with_one_in_view(Switches::default());
    assert!(!fired_within(&mut sim, &mut squad, slot, rounds, 2.0, stand));
    let feet = sim.players[slot].player.pos;
    let shot = [crate::sim::Event::CharacterShot { npc: 0, start: [0.0, 160.0, 200.0], end: [feet[0] + 40.0, 120.0, feet[2]] }];
    squad.start_under_fire(&sim, HUMAN, &shot);
    assert!(fired_within(&mut sim, &mut squad, slot, rounds, 3.0, stand), "shot at and still holding");
}

#[test]
fn a_watched_game_with_no_player_does_not_wait() {
    let (mut sim, mut squad, slot, rounds) = waiting_with_one_in_view(Switches::default());
    assert!(squad.observe(&mut sim, HUMAN).is_some());
    assert!(fired_within(&mut sim, &mut squad, slot, rounds, 5.0, stand));
}

#[test]
fn in_split_screen_any_player_ends_the_wait() {
    let (mut sim, mut squad) = room(0);
    sim.respawn = false;
    let spots = crate::demo::player_spawns(crate::sim::MAX_PLAYERS);
    assert_eq!(sim.add_player(spots[7]), Some(1));
    let nav = squad.nav.take();
    let mut squad = Squad::for_players(None);
    squad.nav = nav;
    for (number, at) in [(1, [8, 9]), (2, [14, 15])] {
        let mut t = squad.sibling();
        assert_eq!(t.raise_team(&mut sim, &at.map(|k: usize| spots[k]), 0.0).len(), 2);
        t.set_plan(number, &[], false);
        squad.add_team(t);
    }
    assert!(squad.lead(&mut sim, 1, 0) && squad.lead(&mut sim, 2, 1));
    squad.set_ai(RainbowAi::Elite, 3);
    squad.hold_for_players();
    squad.tick_led(&mut sim, &[]);
    assert!(squad.holds_fire && squad.others.iter().all(|t| t.holds_fire));
    let walk = Input { forward: true, ..Input::default() };
    squad.tick_led(&mut sim, &[(1, walk)]);
    assert!(!squad.holds_fire && squad.others.iter().all(|t| !t.holds_fire), "the second player moved");
    squad.tick_led(&mut sim, &[]);
    assert!(!squad.holds_fire, "once ready, ready");
}

/// A terrorist's round along `start` to `end`, told to the hold
fn round_told(sim: &Sim, squad: &mut Squad, start: [f32; 3], end: [f32; 3]) {
    squad.start_under_fire(sim, HUMAN, &[crate::sim::Event::CharacterShot { npc: 0, start, end }]);
}

#[test]
fn a_round_past_the_player_far_from_the_team_ends_the_wait() {
    let (mut sim, mut squad, ..) = waiting_with_one_in_view(Switches::default());
    sim.players[HUMAN].player = Player::new([-450.0, 0.0, 450.0]);
    round_told(&sim, &mut squad, [-450.0, 120.0, 0.0], [-450.0, 120.0, 2000.0]);
    assert!(!squad.waits_for_players());
}

#[test]
fn a_round_that_passes_a_man_and_ends_far_off_ends_the_wait() {
    let (sim, mut squad, slot, _) = waiting_with_one_in_view(Switches::default());
    let feet = sim.players[slot].player.pos;
    let (start, end) = ([feet[0] + 40.0, 120.0, feet[2] + 500.0], [feet[0] + 40.0, 120.0, feet[2] - 2000.0]);
    round_told(&sim, &mut squad, start, end);
    assert!(!squad.waits_for_players());
}

#[test]
fn with_no_living_player_the_wait_is_over() {
    let (mut sim, mut squad, ..) = waiting_with_one_in_view(Switches::default());
    squad.tick(&mut sim, HUMAN, Input::default());
    assert!(squad.waits_for_players());
    // Down with no hit to tell of it, as by a fall
    sim.players[HUMAN].respawn_at = Some(sim.time + 100.0);
    squad.tick(&mut sim, HUMAN, Input::default());
    assert!(!squad.waits_for_players(), "no one is left to move or fire");
}

#[test]
fn going_to_watch_ends_the_wait_for_good() {
    let (mut sim, mut squad, ..) = waiting_with_one_in_view(Switches::default());
    assert!(squad.observe(&mut sim, HUMAN).is_some());
    assert!(!squad.waits_for_players());
}

#[test]
fn an_order_of_a_players_ends_the_wait() {
    for command in [Command::GoCode(0), Command::TeamsSearch(crate::sim::squad::SearchScope::All, false), Command::TeamSearch, Command::Regroup, Command::Hold, Command::Go] {
        let (mut sim, mut squad, ..) = waiting_with_one_in_view(Switches::default());
        squad.command(&mut sim, HUMAN, command);
        assert!(!squad.waits_for_players(), "{command:?}");
    }
    let (mut sim, mut squad, ..) = waiting_with_one_in_view(Switches::default());
    squad.command(&mut sim, HUMAN, Command::TeamStatus);
    assert!(squad.waits_for_players(), "asking how they are is no order");
}

#[test]
fn a_new_round_holds_the_fire_again() {
    let (sim, mut squad, ..) = waiting_with_one_in_view(Switches::default());
    round_told(&sim, &mut squad, [0.0, 120.0, 2000.0], [0.0, 120.0, -2000.0]);
    // A man of the last round was hit
    squad.team.hurt_at = 1.0;
    squad.new_round();
    assert!(squad.waits_for_players());
    squad.start_under_fire(&sim, HUMAN, &[]);
    assert!(squad.waits_for_players(), "the last round's hit ended the new one's wait");
}

/// The waiting team with the terrorist after `whom`, told to the hold with no shot of his: whether
/// the wait is over. `seen`: whether the team's man has him in sight
fn waits_over(whom: Option<usize>, seen: bool, slot_is_mate: bool) -> bool {
    let (mut sim, mut squad, slot, rounds) = waiting_with_one_in_view(Switches::default());
    if !seen {
        sim.npcs[0].pos = [0.0, 0.0, 60000.0];
    }
    assert!(!fired_within(&mut sim, &mut squad, slot, rounds, 2.0, stand));
    let whom = whom.map(|w| if slot_is_mate { slot } else { w });
    sim.npcs[0].mind.as_mut().unwrap().target = whom;
    squad.start_under_fire(&sim, HUMAN, &[]);
    !squad.awaits_players
}

#[test]
fn a_seen_terrorist_who_is_after_one_of_ours_ends_the_wait() {
    // After a mate, and after the player
    assert!(waits_over(Some(HUMAN), true, true), "after a mate");
    assert!(waits_over(Some(HUMAN), true, false), "after the player");
}

#[test]
fn a_terrorist_not_after_us_or_not_seen_leaves_the_wait() {
    assert!(!waits_over(None, true, false), "one who has no target");
    assert!(!waits_over(Some(HUMAN), false, true), "one nobody sees");
}
