//! Getting on and off a ladder as the original does (`Sim::ladder_motions`): its motions, the hang, letting go, the view.

use std::rc::Rc;

use super::*;
use crate::collision::{CollisionWorld, Params};
use crate::ladder::{Ladder, LadderMotions, Phase, StripMotions};

const FOOT: V3 = [0.0, 0.0, -130.0];
/// Looking at the wall, the way the climber faces
const WALL: f32 = 0.0;

/// The demo room with a ledge 300 up north of z = -100, a ladder strip up its face and a man at its foot; none without
/// the game's motion files
fn room(rule: bool) -> Option<Sim> {
    LadderMotions::get(false)?;
    let level = Rc::new(crate::demo::map());
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    sim.add_player(FOOT);
    (sim.god, sim.respawn, sim.ladder_run, sim.ladder_motions) = (true, false, true, rule);
    sim.world.add_wall(-100.0, 300.0, 490.0);
    sim.world.add_room_floor(1, 300.0, -100.0, 250.0);
    let wall = crate::sht::Wall { flags: 0, bottom: 0.0, top: 300.0, from: [-50.0, -100.0], to: [50.0, -100.0], normal: [0.0, -1.0] };
    let world = &sim.world;
    let ladder = Ladder::from_wall("test", &wall, world.params().height, StripMotions::fallback(), true, |x, z, y| world.ground_at(x, z, y)).unwrap();
    sim.set_strip_ladders(Some(vec![ladder]));
    sim.set_ladder_walls(true);
    run(&mut sim, held(&[]), 0.2);
    Some(sim)
}

fn held(keys: &[&str]) -> Input {
    let mut input = Input { forward: keys.contains(&"forward"), back: keys.contains(&"back"), use_key: keys.contains(&"use"), run: keys.contains(&"run"), crouch: keys.contains(&"crouch"), ..Input::default() };
    input.set_look(WALL, 0.0);
    input
}

fn run(sim: &mut Sim, input: Input, seconds: f32) {
    for _ in 0..(seconds / TICK).round() as usize {
        sim.tick(&[input], TICK);
    }
}

/// Ticks with `input` until `done`; the seconds it took
fn until(sim: &mut Sim, input: Input, done: impl Fn(&Sim) -> bool) -> f32 {
    for n in 1..(30.0 / TICK) as usize {
        sim.tick(&[input], TICK);
        if done(sim) {
            return n as f32 * TICK;
        }
    }
    panic!("never, at {:?} {:?}", sim.players[0].player.pos, sim.players[0].ladder);
}

fn phase(sim: &Sim) -> Option<Phase> {
    sim.players[0].ladder.map(|l| l.phase)
}

fn climbing(sim: &Sim) -> bool {
    phase(sim).is_some_and(|p| p.height().is_some())
}

/// Presses use and waits until the begin motion is over, with `keys` held
fn mount(sim: &mut Sim, keys: &[&str]) -> f32 {
    sim.tick(&[held(&["use"])], TICK);
    assert!(sim.players[0].ladder.is_some(), "not on the ladder");
    until(sim, held(keys), climbing) + TICK
}

fn y(sim: &Sim) -> f32 {
    sim.players[0].player.pos[1]
}

#[test]
fn he_is_at_his_place_on_the_wall_at_once_and_the_begin_motion_carries_him_up() {
    for ai in [false, true] {
        let Some(mut sim) = room(true) else { return };
        sim.players[0].ai_played = ai;
        sim.tick(&[held(&["use"])], TICK);
        assert!((sim.players[0].player.pos[2] + 122.5).abs() < 0.1 && y(&sim).abs() < 1.0, "{:?}", sim.players[0].player.pos);
        let begin = LadderMotions::get(false).unwrap().begin_up;
        let away = arms::away_seconds(arms::Hand::Gun, arms::Stance { crouched: false, terrorist: false }, false);
        let took = until(&mut sim, held(&["forward"]), climbing) + TICK;
        assert!((took - away - begin.seconds(5.0)).abs() < 0.1, "{took} for {away} and {}", begin.seconds(5.0));
        let rise = begin.velocity[1] * (begin.frames - 5.0);
        assert!((y(&sim) - rise).abs() < 2.0, "rose {} for the motion's {rise}", y(&sim));
    }
}

#[test]
fn the_view_stays_square_to_the_wall_until_the_end_motion_is_over_and_up_and_down_is_free() {
    let Some(mut sim) = room(true) else { return };
    let mut turned = held(&["use"]);
    turned.set_look(70.0, 20.0);
    let mut ended = false;
    for n in 0..2000 {
        sim.tick(&[turned], TICK);
        let Some(on) = sim.players[0].ladder else {
            assert!(n > 0 && ended);
            break;
        };
        ended |= matches!(on.phase, Phase::End { .. });
        assert_eq!((sim.players[0].look.0, sim.players[0].look.1), (quantize(WALL), turned.pitch), "{on:?}");
        assert_eq!(sim.held_yaw(0), Some(dequantize(quantize(WALL))));
        (turned.use_key, turned.forward) = (false, true);
    }
    sim.tick(&[turned], TICK);
    assert_eq!((sim.players[0].look.0, sim.held_yaw(0)), (turned.yaw, None));
}

#[test]
fn the_top_end_motion_puts_him_on_the_floor_up_top_crouching_again_and_he_draws_after() {
    let Some(mut sim) = room(true) else { return };
    run(&mut sim, held(&["crouch"]), 0.2);
    mount(&mut sim, &["forward", "crouch"]);
    assert!(!sim.players[0].player.crouched);
    until(&mut sim, held(&["forward", "crouch"]), |s| matches!(phase(s), Some(Phase::End { .. })));
    let took = until(&mut sim, held(&["crouch"]), |s| phase(s).is_none()) + TICK;
    let end = LadderMotions::get(false).unwrap().end_up;
    assert!((took - end.seconds(3.0)).abs() < 0.05, "{took} for {}", end.seconds(3.0));
    run(&mut sim, held(&["crouch"]), TICK);
    assert!((y(&sim) - 300.0).abs() < 2.0 && sim.players[0].player.pos[2] > -100.0, "{:?}", sim.players[0].player.pos);
    assert!(sim.players[0].player.crouched);
    assert!(sim.players[0].ladder_draw.is_some(), "the item is drawn again");
}

#[test]
fn with_neither_way_held_the_climb_slows_to_a_hang_over_the_same_way_at_any_frame_rate() {
    let mut rises = Vec::new();
    for rate in [30.0, 60.0, 144.0] {
        let Some(mut sim) = room(true) else { return };
        mount(&mut sim, &["forward"]);
        let from = y(&sim);
        let mut last = Vec::new();
        for _ in 0..(3.0 * rate) as usize {
            sim.tick(&[held(&[])], 1.0 / rate);
            last.push(y(&sim));
        }
        let at = |t: f32| last[(t * rate) as usize - 1];
        assert!(at(0.5) - from > 8.0 && at(1.0) > at(0.5), "still going: {} {}", at(0.5), at(1.0));
        assert_eq!(at(1.4), at(3.0), "hung");
        assert!(matches!(phase(&sim), Some(Phase::On { .. })));
        rises.push(at(3.0) - from);
    }
    assert!(rises.iter().all(|r| (r - rises[0]).abs() < 1.5), "{rises:?}");
}

#[test]
fn use_with_neither_way_held_lets_go_half_way_and_he_falls() {
    for rule in [true, false] {
        let Some(mut sim) = room(rule) else { return };
        sim.tick(&[held(&["use"])], TICK);
        until(&mut sim, held(&["forward"]), |s| s.players[0].player.pos[1] > 120.0);
        sim.tick(&[held(&["use"])], TICK);
        if !rule {
            run(&mut sim, held(&[]), 2.0);
            assert!(sim.players[0].ladder.is_some() && y(&sim) > 110.0, "the older rule lets go at an end only");
            continue;
        }
        assert!(matches!(phase(&sim), Some(Phase::StepOff { .. })), "{:?}", phase(&sim));
        let step = LadderMotions::get(false).unwrap().step_off;
        let took = until(&mut sim, held(&[]), |s| phase(s).is_none()) + TICK;
        assert!((took - step.seconds(0.0)).abs() < 0.05, "{took} for {}", step.seconds(0.0));
        assert!(!sim.players[0].player.on_ground, "off the ladder in the air");
        run(&mut sim, held(&[]), 1.5);
        assert!(sim.players[0].player.on_ground && y(&sim).abs() < 2.0, "{:?}", sim.players[0].player.pos);
    }
}

#[test]
fn another_man_in_the_way_stops_the_climb_up_and_down() {
    for (way, keys, other_above) in [("up", "forward", true), ("down", "back", false)] {
        let Some(mut sim) = room(true) else { return };
        mount(&mut sim, &["forward"]);
        until(&mut sim, held(&["forward"]), |s| s.players[0].player.pos[1] > 110.0);
        sim.add_player([0.0, 0.0, -122.5]);
        let height = sim.world.params().height;
        let other = if other_above { y(&sim) + height + 20.0 } else { y(&sim) - height - 20.0 };
        sim.players[1].player.pos = [0.0, other, -122.5];
        let index = 0;
        sim.players[1].ladder = Some(crate::ladder::OnLadder { index, phase: Phase::On { y: other }, lateral: 0.0, going_up: true });
        for _ in 0..(1.0 / TICK) as usize {
            sim.tick(&[held(&[keys]), held(&[])], TICK);
        }
        assert!((y(&sim) - other).abs() >= crate::sim::people::BODY_HEIGHT - 1.0, "{way}: passed into him, {} and {other}", y(&sim));
    }
}

// A man who is dead or down holds nobody, wherever he lies: climbers go on past him
#[test]
fn a_dead_man_at_the_lip_holds_no_climber() {
    let Some(mut sim) = room(true) else { return };
    mount(&mut sim, &["forward"]);
    sim.add_player([0.0, 300.0, -77.5]);
    sim.players[1].player.pos = [0.0, 300.0, -77.5];
    sim.players[1].respawn_at = Some(f32::INFINITY);
    sim.players[1].hp = 0.0;
    for _ in 0..(30.0 / TICK) as usize {
        sim.tick(&[held(&["forward"]), held(&[])], TICK);
        if sim.players[0].ladder.is_none() {
            break;
        }
    }
    assert!(sim.players[0].ladder.is_none() && y(&sim) > 290.0, "held at {}", y(&sim));
}

#[test]
fn with_no_room_to_get_off_he_hangs_at_the_end_and_is_put_into_no_wall() {
    let Some(mut sim) = room(true) else { return };
    // A wall over the landing, just beyond the lip
    sim.world.add_wall(-75.0, 500.0, 490.0);
    mount(&mut sim, &["forward"]);
    for _ in 0..(30.0 / TICK) as usize {
        sim.tick(&[held(&["forward"])], TICK);
        assert!(sim.players[0].ladder.is_some(), "got off at {:?}", sim.players[0].player.pos);
    }
    assert!(y(&sim) > 150.0 && sim.players[0].player.pos[2] < -100.0, "he is at {:?}", sim.players[0].player.pos);
    // He can still let go there
    sim.tick(&[held(&[])], TICK);
    sim.tick(&[held(&["use"])], TICK);
    until(&mut sim, held(&[]), |s| s.players[0].ladder.is_none());
}

#[test]
fn from_letting_go_until_he_has_landed_and_drawn_he_neither_fires_reloads_nor_throws() {
    for keys in ["fire", "reload", "grenade"] {
        let Some(mut sim) = room(true) else { return };
        mount(&mut sim, &["forward"]);
        until(&mut sim, held(&["forward"]), |s| s.players[0].player.pos[1] > 180.0);
        sim.players[0].ammo = 10;
        sim.tick(&[held(&[])], TICK);
        sim.tick(&[held(&["use"])], TICK);
        until(&mut sim, held(&[]), |s| s.players[0].ladder.is_none());
        let mut input = held(&[]);
        (input.fire, input.reload, input.grenade) = (keys == "fire", keys == "reload", keys == "grenade");
        let idle = |s: &Sim| s.players[0].ammo == 10 && s.players[0].reload_until.is_none() && s.players[0].throw.is_none();
        let mut ticks = 0;
        while sim.players[0].ladder_let_go {
            sim.tick(&[input], TICK);
            assert!(idle(&sim), "{keys} in the air or as he lands");
            ticks += 1;
            assert!(ticks < 600);
        }
        assert!(sim.ladder_hands_full(0), "{keys}: drawing");
        sim.tick(&[input], TICK);
        assert!(idle(&sim), "{keys} while drawing");
        run(&mut sim, held(&[]), 3.0);
        assert!(!sim.ladder_hands_full(0));
    }
}

/// Two men of the AI's on the ladder of `room`, men blocking men: `below` climbing up from about 100, `above` hanging
/// 200 over him and climbing down; their ranks as given
fn two_on_it(ranks: [u32; 2], ai: [bool; 2]) -> Option<Sim> {
    let mut sim = room(true)?;
    (sim.human_collision, sim.player_bodies) = (true, true);
    mount(&mut sim, &["forward"]);
    until(&mut sim, held(&["forward"]), |s| s.players[0].player.pos[1] > 20.0);
    sim.add_player([0.0, 0.0, -300.0]);
    let at = sim.players[0].player.pos;
    let high = at[1] + 200.0;
    sim.players[1].player.pos = [at[0], high, at[2]];
    sim.players[1].ladder = Some(crate::ladder::OnLadder { index: 0, phase: Phase::On { y: high }, lateral: 0.0, going_up: false });
    for s in 0..2 {
        (sim.players[s].ai_played, sim.players[s].people.rank) = (ai[s], ranks[s]);
    }
    Some(sim)
}

#[test]
fn of_two_who_meet_the_junior_climbs_away() {
    // The junior is above: he climbs back up and off, and the senior comes after him. The junior below: he climbs down
    for (ranks, junior) in [([1, 2], 1), ([2, 1], 0)] {
        let Some(mut sim) = two_on_it(ranks, [true, true]) else { return };
        let mut turned = false;
        let start = [sim.players[0].player.pos[1], sim.players[1].player.pos[1]];
        for _ in 0..(3.0 / TICK) as usize {
            sim.tick(&[held(&["forward"]), held(&["back"])], TICK);
            let now = sim.players[junior].player.pos[1];
            turned |= if junior == 1 { now > start[1] + 20.0 } else { now < start[0] - 1.0 };
        }
        assert!(turned, "junior {junior} did not climb away: {:?}", [sim.players[0].player.pos, sim.players[1].player.pos]);
    }
}

#[test]
fn the_players_man_never_gives_way_and_the_other_does() {
    let Some(mut sim) = two_on_it([0, 2], [false, true]) else { return };
    let high = sim.players[1].player.pos[1];
    let mut most = high;
    for _ in 0..(3.0 / TICK) as usize {
        sim.tick(&[held(&["forward"]), held(&["back"])], TICK);
        most = most.max(sim.players[1].player.pos[1]);
        assert!(sim.players[0].people.collides);
    }
    assert!(most > high + 20.0, "the other stayed at {most}");
}

#[test]
fn two_of_one_rank_are_stuck_and_then_climb_through_each_other() {
    let Some(mut sim) = two_on_it([2, 2], [true, true]) else { return };
    let start = sim.players[1].player.pos[1];
    let mut through = false;
    for _ in 0..(10.0 / TICK) as usize {
        sim.tick(&[held(&["forward"]), held(&["back"])], TICK);
        through |= sim.players[0].player.pos[1] > sim.players[1].player.pos[1] && sim.players[0].ladder.is_some();
        if through {
            break;
        }
    }
    assert!(through, "from {start}: {:?}", [sim.players[0].player.pos, sim.players[1].player.pos]);
}

#[test]
fn a_man_within_a_bodys_reach_holds_the_climber_and_one_beyond_it_does_not() {
    for (across, holds) in [(70.0, true), (74.0, false)] {
        let Some(mut sim) = room(true) else { return };
        mount(&mut sim, &["forward"]);
        sim.add_player([0.0, 300.0, -122.5 + across]);
        sim.players[1].player.pos = [0.0, 300.0, -122.5 + across];
        for _ in 0..(10.0 / TICK) as usize {
            sim.tick(&[held(&["forward"]), held(&[])], TICK);
        }
        assert_eq!(sim.players[0].ladder.is_some(), holds, "{across} across: {:?}", sim.players[0].player.pos);
    }
}

#[test]
fn a_man_in_the_way_to_the_ladder_refuses_the_mount_until_he_is_gone() {
    let Some(mut sim) = room(true) else { return };
    sim.add_player([0.0, 0.0, -110.0]);
    sim.tick(&[held(&["use"]), held(&[])], TICK);
    assert!(sim.players[0].ladder.is_none(), "got on through him");
    sim.players[1].player.pos = [300.0, 0.0, -300.0];
    sim.tick(&[held(&[]), held(&[])], TICK);
    sim.tick(&[held(&["use"]), held(&[])], TICK);
    assert!(sim.players[0].ladder.is_some());
}

#[test]
fn without_the_rule_he_glides_on_as_before() {
    let Some(mut sim) = room(false) else { return };
    sim.tick(&[held(&["use"])], TICK);
    assert!(matches!(phase(&sim), Some(Phase::Mount { .. })));
}

/// A man at the head of the ladder where a team walks to to press use (`Ladder::mount_spot`), and another behind him:
/// within touch of the place of getting on, 35 behind the wall, and out of touch of where he stands
fn crowded_head() -> Option<(Sim, V3, V3)> {
    let mut sim = room(true)?;
    let l = sim.ladders[0].clone();
    let behind = |d: f32| [l.mid[0] - l.out[0] * d, 300.0, l.mid[2] - l.out[1] * d];
    let spot = l.mount_spot(crate::ladder::End::Top);
    sim.players[0].player.pos = spot;
    sim.add_player(behind(106.0));
    sim.players[1].player.pos = behind(106.0);
    Some((sim, spot, behind(35.0)))
}

#[test]
fn a_man_refused_his_mount_walks_on_at_the_ladder_by_the_same_test_that_refused_him() {
    let Some((mut sim, spot, _)) = crowded_head() else { return };
    let wall = crate::ladder::face_yaw(sim.ladders[0].out);
    let mut press = Input { use_key: true, ..Input::default() };
    press.set_look(wall, 0.0);
    sim.tick(&[press, Input::default()], TICK);
    assert!(sim.players[0].ladder.is_none(), "the man behind the place of getting on did not refuse him");
    sim.players[0].player.pos = spot;
    let mut input = Input::default();
    crate::sim::squad::press_on_to_the_ladder(&sim, 0, 0, false, wall, &mut input);
    assert!(input.forward || input.back || input.left || input.right, "he stands there for ever: {input:?}");
}

#[test]
fn a_man_seated_in_a_vehicle_holds_no_climber() {
    let Some(mut sim) = room(true) else { return };
    let l = sim.ladders[0].clone();
    mount(&mut sim, &["forward"]);
    until(&mut sim, held(&["forward"]), |s| s.players[0].player.pos[1] > 170.0);
    let at = l.stand(0.0, 0.0);
    sim.npcs.push(characters::Npc { pos: [at[0], 90.0, at[2]], floor: 0.0, seated: true, ..Default::default() });
    run(&mut sim, held(&["back"]), 6.0);
    assert!(sim.players[0].ladder.is_none() && y(&sim) < 2.0, "held at {}", y(&sim));
}

#[test]
fn two_men_head_on_on_a_ladder_are_held_until_one_turns_back_or_lets_go() {
    for lets_go in [false, true] {
        let Some(mut sim) = room(true) else { return };
        let l = sim.ladders[0].clone();
        sim.add_player([0.0, 0.0, -130.0]);
        for (slot, h) in [(0usize, 40.0f32), (1, 250.0)] {
            sim.players[slot].player.pos = l.stand(h, 0.0);
            sim.players[slot].ladder = Some(crate::ladder::OnLadder { index: 0, phase: Phase::On { y: h }, lateral: 0.0, going_up: slot == 0 });
        }
        let go = |sim: &mut Sim, a: &[&str], b: &[&str], seconds: f32| {
            for _ in 0..(seconds / TICK) as usize {
                sim.tick(&[held(a), held(b)], TICK);
            }
        };
        go(&mut sim, &["forward"], &["back"], 4.0);
        let met = [sim.players[0].player.pos[1], sim.players[1].player.pos[1]];
        go(&mut sim, &["forward"], &["back"], 2.0);
        assert_eq!(met, [sim.players[0].player.pos[1], sim.players[1].player.pos[1]], "held both ways");
        if lets_go {
            sim.tick(&[held(&["forward"]), held(&["use"])], TICK);
            go(&mut sim, &["forward"], &[], 3.0);
        } else {
            go(&mut sim, &["forward"], &["forward"], 3.0);
        }
        assert!(sim.players[0].player.pos[1] > met[0] + 20.0 || sim.players[0].ladder.is_none(), "lets go {lets_go}: still at {}", met[0]);
    }
}

#[test]
fn with_the_motions_switched_off_or_the_list_replaced_he_is_on_the_ladder_or_falls() {
    for replaced in [false, true] {
        for stage in ["put away", "begin", "climb", "end", "step off"] {
            let Some(mut sim) = room(true) else { return };
            sim.tick(&[held(&["use"])], TICK);
            match stage {
                "begin" => { until(&mut sim, held(&["forward"]), |s| matches!(phase(s), Some(Phase::Begin { .. }))); }
                "climb" => { until(&mut sim, held(&["forward"]), |s| s.players[0].player.pos[1] > 150.0); }
                "end" => { until(&mut sim, held(&["forward"]), |s| matches!(phase(s), Some(Phase::End { .. }))); }
                "step off" => {
                    until(&mut sim, held(&["forward"]), |s| s.players[0].player.pos[1] > 150.0);
                    sim.tick(&[held(&["use"])], TICK);
                }
                _ => {}
            }
            if replaced { sim.set_strip_ladders(Some(Vec::new())) } else { sim.ladder_motions = false }
            run(&mut sim, held(&[]), 3.0);
            let on_floor = y(&sim).abs() < 2.0 || (y(&sim) - 300.0).abs() < 2.0;
            assert!(sim.players[0].ladder.is_some() || on_floor, "{stage}, replaced {replaced}: hangs at {:?}", sim.players[0].player.pos);
            assert!(!sim.ladder_hands_full(0) || sim.players[0].ladder.is_some(), "{stage}: nothing in his hands");
        }
    }
}

#[test]
fn a_climb_does_not_go_on_after_the_round_is_over() {
    for ai in [false, true] {
        for stage in ["begin", "climb"] {
            let Some(mut sim) = room(true) else { return };
            sim.players[0].ai_played = ai;
            sim.tick(&[held(&["use"])], TICK);
            match stage {
                "begin" => { until(&mut sim, held(&["forward"]), |s| matches!(phase(s), Some(Phase::Begin { .. }))); }
                _ => { until(&mut sim, held(&["forward"]), |s| s.players[0].player.pos[1] > 120.0); }
            }
            let (at, was) = (sim.players[0].player.pos, phase(&sim));
            sim.frozen = true;
            run(&mut sim, held(&["forward"]), 2.0);
            assert_eq!((sim.players[0].player.pos, phase(&sim)), (at, was), "{stage}, ai {ai}");
        }
    }
}

// However many stand behind the climb, a man ahead of it holds the climber
#[test]
fn a_man_ahead_holds_the_climber_however_many_touch_him_from_behind() {
    let Some(mut sim) = room(true) else { return };
    let at = [0.0, 100.0, -122.5];
    for n in 0..=crate::sim::people::BUMP_CAP + 1 {
        sim.add_player([0.0, 0.0, -300.0]);
        // All but the last a little below the climb, the last above it
        let y = if n <= crate::sim::people::BUMP_CAP { at[1] - 20.0 } else { at[1] + 40.0 };
        sim.players[n + 1].player.pos = [at[0], y, at[2]];
    }
    let mut met = Vec::new();
    assert!(sim.ladder_held(crate::eventlog::Actor::Player(0), at, true, &mut met), "passed through the man ahead");
    let ahead = crate::sim::people::Who::Player(crate::sim::people::BUMP_CAP + 2);
    assert!(met.contains(&ahead) && met.len() <= crate::sim::people::BUMP_CAP, "{met:?}");
}

// An AI man whose every landing the level blocks does not press on there for ever: after a stuck man's three spans he
// gives the way up and comes down. Short of that he hangs at the end
#[test]
fn an_ai_man_with_no_room_to_get_off_gives_the_ladder_up_and_comes_down() {
    let Some(mut sim) = room(true) else { return };
    sim.world.add_wall(-75.0, 500.0, 490.0);
    mount(&mut sim, &["forward"]);
    let (mut since, mut gave_up, mut reached) = (None, None, None);
    for tick in 0..(60.0 / TICK) as usize {
        let Some(on) = sim.players[0].ladder else { break };
        let mut input = held(if on.going_up { &["forward"] } else { &["back"] });
        let now = tick as f32 * TICK;
        if crate::sim::squad::gives_the_ladder_up(&sim, 0, &mut since, now, &mut input) {
            gave_up.get_or_insert(now);
        }
        if y(&sim) > 150.0 {
            reached.get_or_insert(now);
        }
        sim.tick(&[input], TICK);
    }
    let (Some(gave_up), Some(reached)) = (gave_up, reached) else { panic!("never gave up, at {:?}", sim.players[0].player.pos) };
    assert!(gave_up - reached > 5.0, "gave up at {gave_up}, up there from {reached}");
    assert!(sim.players[0].ladder.is_none() && y(&sim) < 10.0, "still on at {:?} {:?}", sim.players[0].player.pos, sim.players[0].ladder);
}

// A ladder of the game's with a slot between its lip and the roof, where the end motion carries a man over the slot: he is
// put on the roof, not down the slot
#[test]
fn the_end_motion_puts_nobody_down_a_slot_behind_the_lip() {
    let path = "data/map/bt05/bt05.map";
    let found = crate::levels::list_levels().into_iter().find(|l| l.2.to_string_lossy().to_lowercase().ends_with("bt05.map"));
    let Some((_, _, map)) = found else {
        eprintln!("SKIPPED: no {path}");
        return;
    };
    let setup = crate::net::proto::Setup { map: map.to_string_lossy().into_owned(), mission: None, ..crate::net::lab::demo_setup() };
    let Ok(mut sim) = crate::net::setup::build_sim(&setup) else { return };
    let Some(index) = sim.ladders.iter().position(|l| l.name.ends_with("transition110_1.5ladder")) else { return };
    if crate::ladder::LadderMotions::get(false).is_none() {
        return;
    }
    (sim.god, sim.ladder_motions) = (true, true);
    sim.npcs.clear();
    let l = sim.ladders[index].clone();
    let slot = sim.add_player([0.0; 3]).unwrap();
    let y = l.top - 30.0;
    sim.players[slot].player = crate::collision::Player::new(l.stand(y, 0.0));
    sim.players[slot].ladder = Some(crate::ladder::OnLadder { index, phase: Phase::On { y }, lateral: 0.0, going_up: true });
    let mut inputs = vec![Input::default(); slot + 1];
    inputs[slot] = Input { forward: true, run: true, ..Input::default() };
    for _ in 0..(10.0 / TICK) as usize {
        if sim.players[slot].ladder.is_none() {
            break;
        }
        sim.tick(&inputs, TICK);
    }
    let at = sim.players[slot].player.pos;
    assert!(sim.players[slot].ladder.is_none() && at[1] > l.top_floor - sim.world.params().step_up, "he is at {at:?}, the floor to get off on is at {}", l.top_floor);
}

// Letting go high up is a fall like any other: he goes into the air and lands from it. (Getting off takes him down
// some way first, so it starts well over the height a fall needs)
#[test]
fn letting_go_high_on_a_ladder_is_a_fall() {
    let Some(mut sim) = room(true) else { return };
    (sim.falls_hurt, sim.god) = (true, false);
    mount(&mut sim, &["forward"]);
    until(&mut sim, held(&["forward"]), |s| s.players[0].player.pos[1] > 260.0);
    sim.tick(&[held(&[])], TICK);
    sim.tick(&[held(&["use"])], TICK);
    until(&mut sim, held(&[]), |s| s.players[0].plunge.air.is_some());
    assert!(sim.players[0].ladder.is_none());
    until(&mut sim, held(&[]), |s| s.players[0].plunge.landed.is_some());
    // (he counts as landed a little over the floor and settles the rest)
    assert!(y(&sim) < FALL_LAND, "{}", y(&sim));
}

#[test]
fn on_a_ladder_the_spread_goes_by_the_speed_he_climbs_at() {
    let Some(mut sim) = room(true) else { return };
    (sim.modern_handling, sim.tap_growth, sim.bloom_by_speed) = (true, true, true);
    run(&mut sim, held(&[]), 0.5);
    let still = sim.players[0].aim.angle;
    mount(&mut sim, &["forward"]);
    let was = y(&sim);
    run(&mut sim, held(&["forward"]), 0.5);
    assert!(climbing(&sim) && y(&sim) > was + 10.0, "not climbing: {was} to {}", y(&sim));
    assert!(sim.players[0].aim.angle > 1.5 * still, "{} climbing, {still} standing", sim.players[0].aim.angle);
}
