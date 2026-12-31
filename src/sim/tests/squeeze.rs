//! A man between two walls closer together than his body: he walks out along them (`Sim::squeeze_out`).

use std::path::Path;

use super::rainbow_deaths_tests::level_with_a_man;
use super::*;

const CL07: &str = "data/map/cl07/cl07.map";
/// In the frame of the pane `21_glass02`, shot out: where the man stood for good
const IN_FRAME: V3 = [34546.8, 32877.0, 32675.2];
const RADIUS: f32 = sweep::RADIUS;

fn in_the_frame(squeeze_out: bool) -> Option<Sim> {
    let mut sim = level_with_a_man(CL07, IN_FRAME)?;
    sim.world.switch_off("21_glass02");
    (sim.wall_strips, sim.squeeze_out) = (true, squeeze_out);
    Some(sim)
}

/// Where the man of `slot`, put at `IN_FRAME`, is after walking a second along `yaw`; the frame's sides stand at x 34507 and
/// 34577, z 32667 to 32677, and while he is between their ends he stays between them
fn walks(sim: &mut Sim, slot: usize, yaw: f32) -> V3 {
    sim.players[slot].player.pos = IN_FRAME;
    sim.players[slot].player.on_ground = true;
    let mut input = vec![Input::default(); slot + 1];
    input[slot] = Input { forward: true, yaw: quantize(yaw), ..Input::default() };
    for _ in 0..(1.0 / TICK) as usize {
        sim.tick(&input, TICK);
        let p = sim.players[slot].player.pos;
        assert!((32667.0..=32677.0).contains(&p[2]).then(|| (34507.0..=34577.0).contains(&p[0])).unwrap_or(true), "through a side of the frame: {p:?}");
    }
    sim.players[slot].player.pos
}

fn flat(a: V3, b: V3) -> f32 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

#[test]
fn a_man_in_the_empty_window_frame_on_cl07_walks_out_both_ways() {
    let Some(mut sim) = in_the_frame(false) else { return };
    for yaw in [0.0, 180.0] {
        assert_eq!(flat(walks(&mut sim, 0, yaw), IN_FRAME), 0.0, "the rule before holds him, {yaw}");
    }
    sim.squeeze_out = true;
    let ends = [0.0, 180.0].map(|yaw| walks(&mut sim, 0, yaw));
    for end in ends {
        assert!(flat(end, IN_FRAME) > 2.0 * RADIUS, "out: {end:?}");
    }
    assert!((ends[0][2] - IN_FRAME[2]) * (ends[1][2] - IN_FRAME[2]) < 0.0, "one each side: {ends:?}");
}

/// An AI teammate is a slot walked by the same mover; a terrorist walks by the level's faces (`characters::walk_body`)
#[test]
fn a_teammate_and_a_terrorist_in_the_frame_get_out_too() {
    let Some(mut sim) = in_the_frame(true) else { return };
    assert_eq!(sim.add_player(IN_FRAME), Some(1));
    sim.players[0].player.pos = [IN_FRAME[0] + 1000.0, IN_FRAME[1], IN_FRAME[2]];
    for yaw in [0.0, 180.0] {
        assert!(flat(walks(&mut sim, 1, yaw), IN_FRAME) > 2.0 * RADIUS, "the teammate, {yaw}");
    }
    let npc = characters::Npc { pos: IN_FRAME, floor: IN_FRAME[1], ..Default::default() };
    let out = (0..16).filter(|&k| {
        let t = k as f32 * std::f32::consts::TAU / 16.0;
        let mut man = npc.clone();
        for _ in 0..30 {
            let (at, _) = characters::walk_body(&sim.world, &man, [200.0 * TICK * t.sin(), 200.0 * TICK * t.cos()], TICK);
            (man.pos[0], man.pos[2]) = (at[0], at[2]);
        }
        flat(man.pos, IN_FRAME) > 2.0 * RADIUS
    }).count();
    println!("the terrorist gets out {out} of 16 ways");
    assert!(out > 0);
}

/// A man who no strip stops where he stands moves as before, to the last bit
#[test]
fn a_step_of_a_man_not_in_a_squeeze_is_the_same_as_before() {
    for map in [CL07, "data/map/CL08/CL08.map"] {
        let path = Path::new(map);
        if !path.exists() {
            assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and {map} is missing");
            return println!("skipped: no {map}");
        }
        let level = crate::map::read(path).unwrap();
        let sht = crate::sht::read_with_planes(path, &level).unwrap();
        let height = crate::collision::Params::default().height;
        let mut seed = 12345u32;
        let mut roll = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % 10000) as f32 / 10000.0
        };
        let (mut steps, mut pushed) = (0, 0);
        // From by the strips, where the steps that matter are
        for room in &sht.rooms {
            for w in &room.walls {
                for _ in 0..40 {
                    let t = roll();
                    let off = 20.0 + 60.0 * roll();
                    let spot = [w.from[0] + (w.to[0] - w.from[0]) * t + w.normal[0] * off, w.from[1] + (w.to[1] - w.from[1]) * t + w.normal[1] * off];
                    let Some((_, floor)) = sht.floor_of([spot[0], w.bottom + 1.0, spot[1]]) else { continue };
                    let from = [spot[0], floor, spot[1]];
                    if sweep::push_out(&sht, from, from, RADIUS, height).is_some() {
                        continue;
                    }
                    let to = [from[0] + 30.0 * (roll() - 0.5), floor, from[2] + 30.0 * (roll() - 0.5)];
                    let old = sweep::push(&sht, from, to, RADIUS, height);
                    let new = sweep::walk_push(&sht, from, to, RADIUS, height, true);
                    assert_eq!(old.map(|p| p.map(f32::to_bits)), new.map(|p| p.map(f32::to_bits)), "{map} {from:?} {to:?}");
                    steps += 1;
                    pushed += usize::from(old.is_some());
                }
            }
        }
        println!("{map}: {steps} steps the same, {pushed} of them met a strip");
        assert!(steps > 1000 && pushed > 0, "{map}: {steps} {pushed}");
    }
}
