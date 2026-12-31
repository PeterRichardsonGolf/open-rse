//! The original's motion clock (`Sim::motion_clock`): a motion's frames at 33.33 a second, and the speeds and
//! lengths that come from it.

use std::rc::Rc;

use super::*;
use crate::collision::{CollisionWorld, Params};
use crate::motion::OLD_MOTION_FPS;
use crate::sim::movement::{Movement, ground_speed, pace};

/// What the original's clock is to the old one
const FASTER: f32 = (100.0 / 3.0) / 32.55;

fn demo(clock: bool) -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([0.0, 0.0, -350.0]);
    sim.motion_clock = clock;
    sim
}

/// How far a man goes in half a second of `input`
fn gone(clock: bool, ai: bool, input: Input) -> f32 {
    let mut sim = demo(clock);
    sim.players[0].ai_played = ai;
    let from = sim.players[0].player.pos;
    for _ in 0..(0.5 / TICK).round() as usize {
        sim.tick(&[input], TICK);
    }
    let at = sim.players[0].player.pos;
    (at[0] - from[0]).hypot(at[2] - from[2])
}

#[test]
fn a_man_runs_and_walks_at_the_originals_clock_played_or_ai() {
    for ai in [false, true] {
        for (run, m) in [(true, Movement::Run), (false, Movement::Walk)] {
            let input = Input { forward: true, run, ..Input::default() };
            let (old, new) = (gone(false, ai, input), gone(true, ai, input));
            assert!((old - ground_speed(m) * 0.5).abs() < 6.0, "{ai} {m:?}: went {old} without the rule");
            assert!((new / old - FASTER).abs() < 1e-3, "{ai} {m:?}: {new} against {old}");
        }
    }
}

#[test]
fn the_run_is_the_travel_of_its_motion_at_the_originals_frame_time() {
    if !std::path::Path::new("data/motion/tmu_rn.DAM").exists() {
        return;
    }
    let travel = crate::motion::read(std::path::Path::new("data/motion/tmu_rn.DAM")).unwrap().velocity[2].abs();
    let run = ground_speed(Movement::Run) * crate::motion::scale(true);
    assert!((run - travel / 0.03).abs() <= 1.0, "{run} against {}", travel / 0.03);
    assert_eq!(crate::motion::scale(false), 1.0);
    assert_eq!(crate::motion::rate(false), OLD_MOTION_FPS);
    assert!((crate::motion::rate(true) - 100.0 / 3.0).abs() < 1e-4);
}

#[test]
fn a_hostage_and_a_team_follow_at_the_same_clock() {
    let man = |clock| {
        let mut sim = demo(clock);
        sim.npcs.push(characters::Npc { pos: [200.0, 90.0, -100.0], floor: 0.0, ..Default::default() });
        (sim.hostage_speed(0, false), sim.hostage_speed(0, true))
    };
    let (old, new) = (man(false), man(true));
    assert!((new.0 / old.0 - FASTER).abs() < 1e-4 && (new.1 / old.1 - FASTER).abs() < 1e-4, "{old:?} {new:?}");
}

/// The demo room with a ledge 300 up and a ladder strip up its face, a man at its foot, under the ladder motions
fn ladder_room(clock: bool) -> Option<Sim> {
    crate::ladder::LadderMotions::get(clock)?;
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player([0.0, 0.0, -130.0]);
    (sim.god, sim.respawn, sim.ladder_run, sim.ladder_motions, sim.motion_clock) = (true, false, true, true, clock);
    sim.world.add_wall(-100.0, 300.0, 490.0);
    sim.world.add_room_floor(1, 300.0, -100.0, 250.0);
    let wall = crate::sht::Wall { flags: 0, bottom: 0.0, top: 300.0, from: [-50.0, -100.0], to: [50.0, -100.0], normal: [0.0, -1.0] };
    let world = &sim.world;
    let ladder = crate::ladder::Ladder::from_wall("test", &wall, world.params().height, crate::ladder::StripMotions::fallback(), true, |x, z, y| world.ground_at(x, z, y)).unwrap();
    sim.set_strip_ladders(Some(vec![ladder]));
    sim.set_ladder_walls(true);
    for _ in 0..12 {
        sim.tick(&[Input::default()], TICK);
    }
    Some(sim)
}

/// The seconds from the press of use until he climbs, and the height he climbs in the second after
fn climb(clock: bool) -> Option<(f32, f32)> {
    let mut sim = ladder_room(clock)?;
    let mut press = Input { use_key: true, ..Input::default() };
    press.set_look(0.0, 0.0);
    let mut held = Input { forward: true, run: false, ..Input::default() };
    held.set_look(0.0, 0.0);
    sim.tick(&[press], TICK);
    let climbing = |sim: &Sim| sim.players[0].ladder.is_some_and(|l| l.phase.height().is_some());
    let mut ticks = 1;
    while !climbing(&sim) {
        sim.tick(&[held], TICK);
        ticks += 1;
        assert!(ticks < 1800, "never climbed: {:?}", sim.players[0].ladder);
    }
    let from = sim.players[0].player.pos[1];
    for _ in 0..(1.0 / TICK).round() as usize {
        sim.tick(&[held], TICK);
    }
    Some((ticks as f32 * TICK, sim.players[0].player.pos[1] - from))
}

#[test]
fn he_puts_away_gets_on_and_climbs_at_the_originals_clock() {
    let (Some(old), Some(new)) = (climb(false), climb(true)) else { return };
    assert!((new.1 / old.1 - FASTER).abs() < 1e-3, "climbed {} against {}", new.1, old.1);
    // Each of the two motions before the climb is shorter: a tick each at the least
    assert!(new.0 < old.0 && (old.0 / new.0 - FASTER).abs() < 0.02, "{} s against {} s", new.0, old.0);
}

#[test]
fn a_standing_man_judged_for_shots_is_posed_at_the_originals_clock() {
    use crate::net::animation::{Animators, Doing};
    let frame = |clock| {
        let mut a = Animators::for_hits();
        a.motion_clock = clock;
        let mut last = 0.0;
        for _ in 0..61 {
            last = a.update(0, [0.0; 3], 0.0, TICK, Doing::default(), |_| 1000.0, 1.0, 1.0).1;
        }
        last
    };
    let (old, new) = (frame(false), frame(true));
    assert!((new / old - FASTER).abs() < 1e-3, "{new} against {old}");
}

/// The demo room with a man, a character 200 off and the player models' motions; none without the game's files
fn peopled(clock: bool) -> Option<Sim> {
    let chars = characters::Characters::load(std::path::Path::new("data/character/team_hrt/blue_M_a.CRP"), "up_none_cyc")?;
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, Some(chars), Vec::new());
    sim.add_player([0.0, 0.0, -350.0]);
    sim.npcs.push(characters::Npc { pos: [200.0, 90.0, -100.0], floor: 0.0, ..Default::default() });
    sim.motion_clock = clock;
    Some(sim)
}

// The seated are skipped by the floor work, not by the end of a reaction
#[test]
fn a_seated_mans_hit_reaction_ends_too() {
    let Some(mut sim) = peopled(true) else { return };
    sim.npcs[0].seated = true;
    let start = sim.time;
    sim.npcs[0].health.state = crate::combat::NpcState::Reacting { motion: "thdu_1", start };
    for _ in 0..(5.0 / TICK) as usize {
        sim.tick(&[Input::default()], TICK);
    }
    assert_eq!(sim.npcs[0].health.state, crate::combat::NpcState::Idle);
}

#[test]
fn a_hit_reaction_plays_and_ends_at_the_originals_clock() {
    for (clock, fps) in [(false, 30.0), (true, 100.0 / 3.0)] {
        let Some(mut sim) = peopled(clock) else { return };
        let frames = sim.characters.as_ref().unwrap().frames("thdu_1");
        let start = sim.time;
        sim.npcs[0].health.state = crate::combat::NpcState::Reacting { motion: "thdu_1", start };
        sim.players[0].hit = Some(Struck { motion: "thdu_1", start, zone: 0 });
        for _ in 0..30 {
            sim.tick(&[Input::default()], TICK);
        }
        assert!(sim.players[0].hit.is_some(), "{frames} frames, {:?}", sim.seen(0, 0.0).map(|s| s.flinch.map(|f| f.1)));
        let flinch = sim.seen(0, 0.0).and_then(|s| s.flinch).expect("he flinches").1;
        let want = (sim.time - start) * fps;
        assert!((flinch - want).abs() < 0.2, "{clock}: frame {flinch} against {want}");
        while matches!(sim.npcs[0].health.state, crate::combat::NpcState::Reacting { .. }) {
            sim.tick(&[Input::default()], TICK);
            assert!(sim.time - start < 10.0);
        }
        let took = sim.time - start;
        assert!((took - frames / fps).abs() <= TICK * 1.5, "{clock}: {took} s for {frames} frames");
    }
}
