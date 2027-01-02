//! What takes the run or the speed away (`Sim::pace_rules`): a zoom over 3, water, and the way up a slope or a stair.

use std::rc::Rc;

use super::*;
use crate::collision::{CollisionWorld, Params};
use crate::sim::movement::{Climb, Runs, runs, slowdown_sloped, slowdown_tired};

/// The surface code of water, and of a puddle's floor, which is none
const WATER: u32 = 9;
const PUDDLE: u32 = 1;

fn sim_in(world: Option<CollisionWorld>, rule: bool) -> Sim {
    let level = Rc::new(crate::demo::map());
    let world = world.unwrap_or_else(|| CollisionWorld::from_map(&level, Params::default()));
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: false };
    let npcs = vec![Npc { pos: [300.0, 0.0, 300.0], floor: 0.0, name: "Tango".into(), terrorist: true, ..Npc::default() }];
    let mut sim = Sim::new(level, world, config, None, npcs);
    sim.add_player([0.0, 0.0, -400.0]);
    sim.players[0].player.on_ground = true;
    (sim.pace_rules, sim.weapon_zooms) = (rule, true);
    sim
}

/// A way up along +z from z = -200 at `angle` degrees, as a stair's floor carries a man
fn stair(angle: f32) -> CollisionWorld {
    let mut world = CollisionWorld::floor_with_boxes(0.0, 5000.0, &[]);
    world.add_ramp(-200.0, 2000.0, 2200.0 * angle.to_radians().tan(), 200.0);
    world
}

#[derive(Clone, Copy)]
enum Way { Forward, Back, Side }

fn keys(way: Way, run: bool, yaw: f32) -> Input {
    let mut input = Input { run, forward: matches!(way, Way::Forward), back: matches!(way, Way::Back), right: matches!(way, Way::Side), ..Input::default() };
    input.set_look(yaw, 0.0);
    input
}

/// Holds the man's view at a magnification of `zoom`
fn look_through(sim: &mut Sim, zoom: f32) {
    let angle = crate::gadget::view_angle(zoom);
    let l = sim.gadgets.loadout(0);
    (l.zoom_angle, l.zoom_start, l.zoom_target, l.zoom_elapsed, l.zoom_duration) = (angle, angle, angle, 0.0, 1e9);
}

/// The speed over the ground held for a second, after `warm` seconds of the same keys
fn speed(sim: &mut Sim, input: Input, warm: f32) -> f32 {
    for _ in 0..(warm / TICK) as usize {
        sim.tick(&[input], TICK);
    }
    let from = sim.players[0].player.pos;
    let ticks = (1.0 / TICK).round() as usize;
    for _ in 0..ticks {
        sim.tick(&[input], TICK);
    }
    let to = sim.players[0].player.pos;
    (to[0] - from[0]).hypot(to[2] - from[2]) / (ticks as f32 * TICK)
}

fn near(got: f32, want: f32, by: f32) -> bool {
    (got - want).abs() <= want.abs() * by
}

/// Level ground, looking through `zoom` on the floor `surface`
fn on_the_level(rule: bool, modern: bool, zoom: f32, surface: u32, way: Way, run: bool) -> f32 {
    let mut sim = sim_in(None, rule);
    sim.modern_handling = modern;
    sim.surfaces = vec![Some(surface); 64];
    sim.players[0].player.pos = [0.0, 0.0, 0.0];
    look_through(&mut sim, zoom);
    // Backwards and to the side there is a wall within reach of a long walk: a short one
    for _ in 0..6 {
        sim.tick(&[keys(way, run, 0.0)], TICK);
    }
    sim.players[0].moved_speed
}

#[test]
fn what_run_gives_by_zoom_water_and_stance() {
    let all = |ahead, back, side| Runs { ahead, back, side };
    assert_eq!(runs(true, 1.0, false, false), all(true, true, true));
    assert_eq!(runs(true, 1.5, false, false), all(true, false, true));
    assert_eq!(runs(true, 3.0, false, false), all(true, false, true));
    assert_eq!(runs(true, 3.5, false, false), all(false, false, false));
    assert_eq!(runs(true, 1.0, true, false), all(false, false, true));
    assert_eq!(runs(true, 1.0, false, true), all(true, false, true));
    assert_eq!(runs(false, 1.0, false, false), all(false, false, false));
}

#[test]
fn a_zoom_over_three_takes_the_run_away_with_either_handling() {
    for modern in [false, true] {
        let v = |zoom, way, run| on_the_level(true, modern, zoom, PUDDLE, way, run);
        let (walk, run, back, run_back) = (v(1.0, Way::Forward, false), v(1.0, Way::Forward, true), v(1.0, Way::Back, false), v(1.0, Way::Back, true));
        let (slow_side, fast_side) = (v(1.0, Way::Side, false), v(1.0, Way::Side, true));
        assert!(run > walk && run_back >= back && fast_side > slow_side, "{walk} {run} {back} {run_back} {slow_side} {fast_side}");
        assert_eq!((v(3.0, Way::Forward, true), v(3.5, Way::Forward, true)), (run, walk), "modern {modern}");
        assert_eq!((v(3.0, Way::Side, true), v(3.5, Way::Side, true)), (fast_side, slow_side), "modern {modern}");
        assert_eq!(v(1.5, Way::Back, true), back, "modern {modern}");
        // Without the rule the zoom asks nothing of the legs
        assert_eq!(on_the_level(false, modern, 3.5, PUDDLE, Way::Forward, true), run);
    }
}

#[test]
fn water_takes_the_run_away_forward_and_back_and_a_puddle_does_not() {
    let v = |surface, way, run| on_the_level(true, false, 1.0, surface, way, run);
    assert_eq!(v(WATER, Way::Forward, true), v(PUDDLE, Way::Forward, false));
    assert_eq!(v(WATER, Way::Back, true), v(PUDDLE, Way::Back, false));
    assert_eq!(v(WATER, Way::Side, true), v(PUDDLE, Way::Side, true));
    assert!(v(PUDDLE, Way::Forward, true) > v(PUDDLE, Way::Forward, false));
    // The way he moves is told as the walk it is, and he is no runner
    let mut sim = sim_in(None, true);
    sim.surfaces = vec![Some(WATER); 64];
    sim.spread_by_gait = true;
    sim.tick(&[keys(Way::Forward, true, 0.0)], TICK);
    assert!(!sim.players[0].running);
    assert_eq!(sim.players[0].spread_way, 2);
}

#[test]
fn the_way_up_is_read_between_the_last_two_notes() {
    let slope = |rise: f32, level: f32| {
        let mut c = Climb::default();
        c.walked([0.0, 0.0, 0.0]);
        for _ in 0..(0.3 / TICK) as usize {
            c.walked([level, rise, 0.0]);
        }
        c.factor()
    };
    assert!((slope(10f32.to_radians().tan() * 90.0, 90.0) - 1.1763).abs() < 1e-3);
    assert_eq!(slope(200.0, 90.0), 2.0, "2 at most");
    assert_eq!((slope(-30.0, 90.0), slope(0.0, 90.0), slope(30.0, 0.05), slope(0.05, 90.0)), (1.0, 1.0, 1.0, 1.0));
    // With load and wounds never more than 1.4 in all
    assert!((slowdown_sloped(None, 0, false, 1.18) - 1.0 / 1.18).abs() < 1e-6);
    assert_eq!(slowdown_sloped(None, 0, false, 2.0), 1.0 / 1.4);
    assert!((slowdown_sloped(Some(230), 0, false, 1.1) - 1.0 / (1.2262 * 1.1)).abs() < 1e-3);
    assert_eq!(slowdown_sloped(Some(230), 0, false, 1.18), 1.0 / 1.4);
    assert_eq!(slowdown_sloped(Some(230), 2, false, 1.0), slowdown_tired(Some(230), 2, false));
}

/// A run up the stair of `angle` degrees, and the run down it again
fn up_and_down(angle: f32, rule: bool, ai: bool, elite: bool) -> (f32, f32) {
    let mut sim = sim_in(Some(stair(angle)), rule);
    (sim.players[0].ai_played, sim.players[0].elite_played) = (ai, elite);
    sim.players[0].player.pos = [0.0, 0.0, -300.0];
    let up = speed(&mut sim, keys(Way::Forward, true, 0.0), 1.0);
    let down = speed(&mut sim, keys(Way::Forward, true, 180.0), 0.5);
    (up, down)
}

#[test]
fn a_stair_slows_the_way_up_only() {
    let level = on_the_level(true, false, 1.0, PUDDLE, Way::Forward, true);
    let (up, down) = up_and_down(30.0, false, false, false);
    assert!(near(up, level, 0.06) && near(down, level, 0.06), "without the rule {up} {down}, level {level}");
    // The man played, a stock teammate (a watched man is one of these) and an Elite one
    for (ai, elite) in [(false, false), (true, false), (true, true)] {
        let (up, down) = up_and_down(30.0, true, ai, elite);
        assert!(near(up, level / 1.4, 0.06) && near(down, level, 0.06), "ai {ai}: {up} {down}, level {level}");
        let (up, _) = up_and_down(10.0, true, ai, elite);
        assert!(near(up, level / 1.1763, 0.05), "ai {ai}: {up}, level {level}");
    }
}

#[test]
fn a_man_slowed_by_a_stair_is_still_heard_running() {
    let mut sim = sim_in(Some(stair(30.0)), true);
    sim.players[0].player.pos = [0.0, 0.0, -300.0];
    speed(&mut sim, keys(Way::Forward, true, 0.0), 0.5);
    let p = &sim.players[0];
    assert_eq!(crate::stp::Pace::of_speed(p.moved_speed / p.walk_share, false), crate::stp::Pace::Run, "{} {}", p.moved_speed, p.walk_share);
    assert!(p.running);
}

/// Character 0 walked by hand by `by` a tick for a second
fn walk_the_character(sim: &mut Sim, by: V3) {
    for _ in 0..(1.0 / TICK) as usize {
        let n = &mut sim.npcs[0];
        n.pos = [n.pos[0] + by[0], n.pos[1] + by[1], n.pos[2] + by[2]];
        n.floor += by[1];
        sim.tick(&[Input::default()], TICK);
    }
}

#[test]
fn a_character_is_slowed_on_the_way_up_and_wades_on_water() {
    let mut sim = sim_in(None, true);
    walk_the_character(&mut sim, [0.0, 1.0, -1.7]);
    assert_eq!(sim.npc_slow(0), 1.0 / 1.4);
    let mind = terrorist::tests::going(characters::Gait::Walk);
    let level = mind.walk_speed(&Npc::default(), None, None, false);
    assert!((mind.walk_speed(&sim.npcs[0], None, None, false) - level / 1.4).abs() < 0.01);
    walk_the_character(&mut sim, [0.0, -1.0, -1.7]);
    assert_eq!(sim.npc_slow(0), 1.0, "down again");

    let mut sim = sim_in(None, true);
    sim.surfaces = vec![Some(WATER); 64];
    walk_the_character(&mut sim, [0.0, 0.0, -1.7]);
    assert!(sim.npcs[0].wading);
    let running = terrorist::tests::going(characters::Gait::Run);
    assert_eq!(running.walk_speed(&sim.npcs[0], None, None, false), level, "he walks");
}

#[test]
fn a_hostage_in_a_hurry_walks_on_water() {
    let step = |wading: bool, hurry: bool| {
        let mut sim = sim_in(None, true);
        sim.npcs[0].wading = wading;
        let from = sim.npcs[0].pos;
        let mut path = vec![([from[0], 0.0, from[2] - 500.0], None)];
        sim.walk_hostage(&mut path, 0, hurry, false, TICK, &mut Vec::new());
        (sim.npcs[0].pos[2] - from[2]).abs()
    };
    assert!(step(false, true) > step(false, false) && step(false, false) > 0.0);
    assert_eq!(step(true, true), step(false, false));
}

#[test]
fn a_joined_players_scope_takes_the_run_out_of_what_he_sends() {
    for (zoom, way, sent) in [(1.0, Way::Forward, true), (3.0, Way::Forward, true), (3.5, Way::Forward, false), (3.5, Way::Side, false), (1.5, Way::Back, false), (1.5, Way::Side, true)] {
        let mut client = sim_in(None, true);
        look_through(&mut client, zoom);
        let pressed = keys(way, true, 0.0);
        let input = Input { run: client.run_to_send(0, &pressed), ..pressed };
        assert_eq!(input.run, sent, "{zoom}");
        // The server has him at no zoom, and both have him go the same way
        let went = |sim: &mut Sim| {
            sim.surfaces = vec![Some(PUDDLE); 64];
            sim.players[0].player.pos = [0.0, 0.0, 0.0];
            for _ in 0..6 {
                sim.tick(&[input], TICK);
            }
            sim.players[0].player.pos
        };
        assert_eq!(went(&mut client), went(&mut sim_in(None, true)), "{zoom}");
        client.pace_rules = false;
        assert!(client.run_to_send(0, &pressed));
    }
}
