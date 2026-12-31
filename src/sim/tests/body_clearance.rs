//! Living men and walls (`Sim::body_clearance`): no hit on a limb past a wall from its man's body.

use std::rc::Rc;

use super::*;
use crate::collision::{CollisionWorld, Params};
use crate::mission::Stance;

const MODEL: &str = "data/character/team_hrt/blue_M_a.CRP";

/// A flat floor with `walls`, a standing man at the origin with the game's model, and a player far off. None without
/// the game's data.
fn room(walls: &[(V3, V3)]) -> Option<Sim> {
    room_in(CollisionWorld::floor_with_boxes(0.0, 2000.0, walls))
}

/// As `room`, in a world of the test's own
fn room_in(world: CollisionWorld) -> Option<Sim> {
    if !std::path::Path::new(MODEL).exists() {
        eprintln!("SKIPPED: no game data ({MODEL})");
        return None;
    }
    let level = Rc::new(crate::demo::map());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: false };
    let Some(chars) = characters::Characters::load(std::path::Path::new(MODEL), "up_none_cyc") else {
        eprintln!("SKIPPED: {MODEL} cannot be read");
        return None;
    };
    if chars.rig.is_none() {
        eprintln!("SKIPPED: {MODEL} has no skeleton to pose it by");
        return None;
    }
    let npcs = vec![characters::Npc { stance: Some(Stance::Stand), name: "Tango".into(), ..Default::default() }];
    let mut sim = Sim::new(level, world, config, Some(chars), npcs);
    sim.add_player([0.0, 0.0, -350.0]);
    Some(sim)
}

/// The point of the man `who` farthest toward +x
fn farthest(sim: &Sim, who: Actor) -> V3 {
    sim.living(who).unwrap().points.into_iter().max_by(|a, b| a[0].total_cmp(&b[0])).unwrap()
}

/// A thin wall between a man's body and the point of him farthest toward +x, and that point
fn wall_through_arm(who: Actor, pose: impl Fn(&[(V3, V3)]) -> Option<Sim>) -> Option<(Sim, V3)> {
    let at = farthest(&pose(&[])?, who);
    let sim = pose(&[([at[0] - 5.0, 0.0, -300.0], [at[0] - 3.0, 300.0, 300.0])])?;
    Some((sim, at))
}

/// Whether a bullet coming from +x at `at` strikes a man
fn shot_from_beyond(sim: &mut Sim, by: Shooter, at: V3) -> bool {
    let mut ev = Vec::new();
    sim.bullet([at[0] + 200.0, at[1], at[2]], [-1.0, 0.0, 0.0], by, &mut ev);
    ev.iter().any(|e| matches!(e, Event::Shot { hit_character: true, .. } | Event::BodyHit { .. } | Event::OperativeHit { .. }))
}

#[test]
fn an_arm_through_a_wall_is_shot_only_without_the_rule() {
    for on in [false, true] {
        let Some((mut sim, at)) = wall_through_arm(Actor::Npc(0), room) else { return };
        sim.body_clearance = on;
        assert_eq!(shot_from_beyond(&mut sim, Shooter::Player(0), at), !on, "rule {on}");
    }
}

#[test]
fn an_operatives_arm_through_a_wall_is_shot_only_without_the_rule() {
    // The player at the origin, the terrorist far off to shoot him
    let operative = |walls: &[(V3, V3)]| {
        let mut sim = room(walls)?;
        sim.players[0].player.pos = [0.0; 3];
        sim.npcs[0].pos = [0.0, 0.0, 300.0];
        Some(sim)
    };
    for on in [false, true] {
        let Some((mut sim, at)) = wall_through_arm(Actor::Player(0), operative) else { return };
        sim.body_clearance = on;
        assert_eq!(shot_from_beyond(&mut sim, Shooter::Character(0), at), !on, "rule {on}");
    }
}

#[test]
fn a_man_peeking_a_corner_is_shot_with_and_without_the_rule() {
    // A wall that ends short of him, beside the line of the shot
    for on in [false, true] {
        let Some(mut sim) = room(&[([20.0, 0.0, -300.0], [30.0, 300.0, -40.0])]) else { return };
        sim.body_clearance = on;
        let chest = sim.living(Actor::Npc(0)).unwrap().chest;
        assert!(shot_from_beyond(&mut sim, Shooter::Player(0), chest), "rule {on}");
    }
}

/// A man with a wall 10 into the point of him farthest toward +x, run for two seconds: how far he moved, how deep he
/// is after, and whether he still sees a point far ahead
fn stood_too_near(on: bool) -> Option<(f32, f32, bool)> {
    let at = farthest(&room(&[])?, Actor::Npc(0));
    let wall = at[0] - 10.0;
    let mut sim = room(&[([wall, 0.0, -300.0], [wall + 2.0, 300.0, 300.0])])?;
    sim.body_clearance = on;
    for _ in 0..120 {
        sim.tick(&[Input::default()], TICK);
    }
    let n = &sim.npcs[0];
    let deep = farthest(&sim, Actor::Npc(0))[0] - wall;
    let moved = n.pos[0].hypot(n.pos[2]);
    let sees = sim.world.raycast_hit([n.pos[0], n.floor + 150.0, n.pos[2]], [0.0, 0.0, 1.0], 500.0).is_none();
    Some((moved, deep, sees))
}

#[test]
fn a_man_standing_in_a_wall_steps_back_out_of_it_only_with_the_rule() {
    let Some((moved, deep, _)) = stood_too_near(false) else { return };
    assert!(moved < 0.1 && deep > 5.0, "{moved} {deep}");
    let (moved, deep, sees) = stood_too_near(true).unwrap();
    assert!(deep <= 5.0 && moved > 5.0 && moved <= 40.0 && sees, "{moved} {deep} {sees}");
}

#[test]
fn a_man_a_human_plays_is_never_stepped() {
    let operative = |walls: &[(V3, V3)]| {
        let mut sim = room(walls)?;
        sim.players[0].player.pos = [0.0; 3];
        sim.npcs[0].pos = [0.0, 0.0, 300.0];
        Some(sim)
    };
    // Where the game's own walking leaves him, with and without the rule
    let ends = [false, true].map(|on| {
        let (mut sim, _) = wall_through_arm(Actor::Player(0), operative)?;
        sim.body_clearance = on;
        for _ in 0..60 {
            sim.tick(&[Input::default()], TICK);
        }
        Some(sim.players[0].player.pos)
    });
    assert_eq!(ends[0], ends[1]);
}

#[test]
fn an_operative_the_ai_plays_steps_back_as_a_terrorist_does() {
    let operative = |walls: &[(V3, V3)]| {
        let mut sim = room(walls)?;
        sim.players[0].player.pos = [0.0; 3];
        sim.npcs[0].pos = [0.0, 0.0, 300.0];
        Some(sim)
    };
    let Some((mut sim, _)) = wall_through_arm(Actor::Player(0), operative) else { return };
    (sim.body_clearance, sim.players[0].ai_played) = (true, true);
    for _ in 0..60 {
        sim.tick(&[Input::default()], TICK);
    }
    assert!(sim.players[0].player.pos[0] < -1.0, "{:?}", sim.players[0].player.pos);
}

#[test]
fn a_man_is_not_stepped_to_where_someone_new_comes_into_sight() {
    let Some(clear) = room(&[]) else { return };
    let wall = farthest(&clear, Actor::Npc(0))[0] - 10.0;
    // A screen between him and another man, that hides the other only from where he stands
    let poke = ([wall, 0.0, -100.0], [wall + 2.0, 300.0, 100.0]);
    let screen = ([-3.0, 0.0, 150.0], [40.0, 300.0, 152.0]);
    let mut sim = room(&[poke, screen]).unwrap();
    sim.players[0].player.pos = [0.0, 0.0, 300.0];
    // He is of the other side
    sim.npcs[0].mind = Some(terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 3000.0, crate::sim::aim::MP5K, 30, 3));
    sim.body_clearance = true;
    let sight = |sim: &Sim| {
        let n = &sim.npcs[0];
        sim.sees(sim.npc_eye(n), sim.eye(0))
    };
    assert!(!sight(&sim));
    for _ in 0..120 {
        sim.tick(&[Input::default()], TICK);
    }
    assert!(!sight(&sim), "{:?}", sim.npcs[0].pos);
}

#[test]
fn a_man_who_has_moved_on_from_where_he_last_stood_is_stepped_from_where_he_is_now() {
    let Some(clear) = room(&[]) else { return };
    let wall = farthest(&clear, Actor::Npc(0))[0] - 10.0;
    let mut sim = room(&[([wall, 0.0, -100.0], [wall + 2.0, 300.0, 100.0])]).unwrap();
    sim.body_clearance = true;
    // He stood first well away from where he ends up
    sim.npcs[0].pos = [-60.0, 0.0, 0.0];
    sim.tick(&[Input::default()], TICK);
    sim.npcs[0].pos = [0.0, 0.0, 0.0];
    for _ in 0..120 {
        sim.tick(&[Input::default()], TICK);
    }
    let deep = farthest(&sim, Actor::Npc(0))[0] - wall;
    assert!(deep <= 5.0, "{deep} {:?}", sim.npcs[0].pos);
}

/// What `cast` meets along -x from `from`
type Cast<'a> = dyn Fn(V3) -> Option<(u8, f32)> + 'a;

/// A line along -x whose first part (`cast` gives the zone and the x of what it meets) has another well behind it: the
/// x of a wall between the two, wholly past which the first one lies, the line's start, and the two zones. No joint of
/// `chain` this side of the wall looks at the first one through the line's own slit
fn limb_before_body(cast: &Cast, chain: clearance::Body) -> (f32, V3, u8, u8) {
    for y in (20..170).step_by(3) {
        for z in (-60..60).step_by(3) {
            let from = [300.0, y as f32, z as f32];
            let Some((limb, limb_x)) = cast(from) else { continue };
            let mut x = limb_x;
            // Through the first part to its far side, and on to what is behind it
            let mut next = None;
            for _ in 0..8 {
                next = cast([x - 0.5, from[1], from[2]]);
                match next {
                    Some((zone, at)) if zone == limb => x = at,
                    _ => break,
                }
            }
            let Some((body, at)) = next.filter(|n| n.0 != limb) else { continue };
            let wall = x - 2.0;
            let slit_seen = chain.iter().flatten().filter(|j| j[0] < wall).any(|j| [wall + 2.0, limb_x].iter().any(|&px| {
                let t = (wall - j[0]) / (px - j[0]);
                (j[1] + (from[1] - j[1]) * t - from[1]).abs() < 1.5 && (j[2] + (from[2] - j[2]) * t - from[2]).abs() < 1.5
            }));
            if at < wall - 3.0 && chain[0][0][0] < wall - 8.0 && !slit_seen {
                return (wall, from, limb, body);
            }
        }
    }
    panic!("no line through a limb and then another part");
}

#[test]
fn a_limb_past_a_wall_is_passed_and_the_same_round_hits_the_man_behind_it() {
    let Some(clear) = room(&[]) else { return };
    let cast = |o: V3| clear.characters.as_ref().unwrap().raycast(&clear.npcs[0], clear.time, clear.fall_clock(), o, [-1.0, 0.0, 0.0]).map(|h| (h.zone, h.point[0]));
    let (x, from, limb, body) = limb_before_body(&cast, clear.living(Actor::Npc(0)).unwrap().chain);
    let mut sim = room(&slit(x, from)).unwrap();
    sim.body_clearance = true;
    let mut ev = Vec::new();
    sim.bullet(from, [-1.0, 0.0, 0.0], Shooter::Player(0), &mut ev);
    let zone = ev.iter().find_map(|e| match e {
        Event::BodyHit { npc: 0, zone, .. } => Some(*zone),
        _ => None,
    });
    assert_eq!(zone, Some(body), "not the limb ({limb}): {ev:?}");
    assert_eq!(sim.stood.refused.get(), 1, "the refusal is counted");
}

#[test]
fn an_operatives_limb_past_a_wall_is_passed_and_the_same_round_hits_him_behind_it() {
    let operative = |walls: &[(V3, V3)]| {
        let mut sim = room(walls)?;
        sim.players[0].player.pos = [0.0; 3];
        sim.npcs[0].pos = [0.0, 0.0, 300.0];
        Some(sim)
    };
    let Some(clear) = operative(&[]) else { return };
    let cast = |o: V3| clear.body_hit(0, 0.0, o, [-1.0, 0.0, 0.0]).map(|(d, _, zone)| (zone.unwrap_or(0), o[0] - d));
    let (x, from, limb, body) = limb_before_body(&cast, clear.living(Actor::Player(0)).unwrap().chain);
    let mut sim = operative(&slit(x, from)).unwrap();
    sim.body_clearance = true;
    let mut ev = Vec::new();
    sim.bullet(from, [-1.0, 0.0, 0.0], Shooter::Character(0), &mut ev);
    let zone = ev.iter().find_map(|e| match e {
        Event::OperativeHit { player: 0, zone, .. } => Some(*zone),
        _ => None,
    });
    assert_eq!(zone, Some(body), "not the limb ({limb}): {ev:?}");
    assert_eq!(sim.stood.refused.get(), 1, "the refusal is counted");
}

#[test]
fn a_mans_body_is_where_the_models_hips_are() {
    let Some(mut sim) = room(&[]) else { return };
    sim.npcs[0].stance = Some(Stance::Kneel);
    let hips = sim.living(Actor::Npc(0)).unwrap().pelvis;
    assert!(hips[1] < 80.0, "a kneeling man's hips at {hips:?}");
}

#[test]
fn a_head_leant_round_a_jamb_is_hit_though_hips_and_chest_do_not_see_past_it() {
    let Some(clear) = room(&[]) else { return };
    let chars = clear.characters.as_ref().unwrap();
    let bones = chars.bones(&clear.npcs[0], 0.0, clear.fall_clock(), 0.0).unwrap();
    let rig = chars.rig.as_ref().unwrap();
    let at = |name: &str| chars.placement(&clear.npcs[0]).to_world(bones[rig.skeleton.bones.iter().position(|b| b.name == name).unwrap()].pos);
    let (chest, neck, head) = (at("Chest"), at("Neck"), at("Head"));
    let (point, x) = ([head[0] + 40.0, head[1], head[2]], head[0] + 20.0);
    let over = |from: V3| from[1] + (point[1] - from[1]) * (x - from[0]) / (point[0] - from[0]);
    assert!(over(neck) > over(chest) + 1.0, "{chest:?} {neck:?} {head:?}");
    // A jamb whose top is between the line from the chest and the line from the neck
    let sim = room(&[([x, 0.0, -300.0], [x + 0.5, (over(chest) + over(neck)) / 2.0, 300.0])]).unwrap();
    assert!(!sim.cut_off(Actor::Npc(0), point));
    // The same jamb to the roof does stand between
    let sim = room(&[([x, 0.0, -300.0], [x + 0.5, 400.0, 300.0])]).unwrap();
    assert!(sim.cut_off(Actor::Npc(0), point));
}

#[test]
fn glass_stands_between_nobody_and_his_limbs() {
    let Some(clear) = room(&[]) else { return };
    let point = farthest(&clear, Actor::Npc(0));
    let x = point[0] - 4.0;
    let pane = [[x, 0.0, -300.0], [x, 0.0, 300.0], [x, 300.0, 300.0], [x, 300.0, -300.0]];
    let sim = room_in(CollisionWorld::floor_with_panes(0.0, 2000.0, &[], &[("pane", pane)])).unwrap();
    assert!(!sim.cut_off(Actor::Npc(0), point));
    // A wall where the pane is does stand between
    let sim = room(&[([x, 0.0, -300.0], [x + 0.5, 300.0, 300.0])]).unwrap();
    assert!(sim.cut_off(Actor::Npc(0), point));
}

#[test]
fn a_leaf_between_separates_however_far_open_and_after_a_round_has_gone_through_it() {
    let Some(clear) = room(&[]) else { return };
    let point = farthest(&clear, Actor::Npc(0));
    let x = point[0] - 4.0;
    let mut sim = room_in(CollisionWorld::floor_with_door(0.0, 2000.0, &[], ([x, 0.0, -300.0], [x + 1.0, 300.0, 300.0]))).unwrap();
    assert!(sim.cut_off(Actor::Npc(0), point), "shut");
    sim.door_states[0].open = 1.0;
    assert!(sim.cut_off(Actor::Npc(0), point), "open");
    sim.door_states[0].open = 0.0;
    sim.world.set_door_ray(0, false);
    assert!(sim.cut_off(Actor::Npc(0), point), "gone through");
}

#[test]
fn a_man_struck_by_a_round_is_not_posed_a_second_time_for_the_wall_check() {
    let Some(mut sim) = room(&[]) else { return };
    sim.body_clearance = true;
    let chest = sim.living(Actor::Npc(0)).unwrap().chest;
    clearance::POSES.with(|n| n.set(0));
    assert!(shot_from_beyond(&mut sim, Shooter::Player(0), chest));
    assert_eq!(clearance::POSES.with(|n| n.get()), 0);
}

#[test]
fn a_man_behind_the_wall_a_round_ends_at_is_not_posed() {
    let Some(mut sim) = room(&[([200.0, 0.0, -300.0], [210.0, 300.0, 300.0])]) else { return };
    sim.players[0].player.pos = [0.0; 3];
    sim.npcs[0].pos = [0.0, 0.0, 300.0];
    sim.body_clearance = true;
    clearance::POSES.with(|n| n.set(0));
    let mut ev = Vec::new();
    sim.bullet([300.0, 100.0, 0.0], [-1.0, 0.0, 0.0], Shooter::Character(0), &mut ev);
    assert_eq!(clearance::POSES.with(|n| n.get()), 0);
}

/// A man with a wall 30 into the point of him farthest toward +x, ticked until he has begun to step back
fn stepping() -> Option<Sim> {
    let at = farthest(&room(&[])?, Actor::Npc(0));
    let wall = at[0] - 30.0;
    let mut sim = room(&[([wall, 0.0, -300.0], [wall + 2.0, 300.0, 300.0])])?;
    sim.body_clearance = true;
    for _ in 0..60 {
        sim.tick(&[Input::default()], TICK);
        if sim.npcs[0].pos[0] < -1.5 {
            return Some(sim);
        }
    }
    panic!("he never stepped");
}

#[test]
fn a_step_stops_when_a_man_comes_into_its_way() {
    let Some(mut sim) = stepping() else { return };
    let began = sim.npcs[0].pos;
    // A teammate set down just behind him, inside two men's room
    sim.players[0].player.pos = [began[0] - 70.0, 0.0, began[2]];
    for _ in 0..40 {
        sim.tick(&[Input::default()], TICK);
    }
    assert!(sim.npcs[0].pos[0] > began[0] - 0.5, "{began:?} {:?}", sim.npcs[0].pos);
}

#[test]
fn a_man_who_has_surrendered_or_is_stunned_or_reloading_is_not_stepped() {
    for what in ["stunned", "reloading", "surrendered"] {
        let Some(mut sim) = stepping() else { return };
        match what {
            "stunned" => sim.npcs[0].stunned_until = sim.time + 100.0,
            "reloading" => sim.npcs[0].reload = Some(sim.time + 100.0),
            _ => {
                sim.npcs[0].mind = Some(terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 1.0, crate::sim::aim::MP5K, 30, 3));
                sim.npcs[0].mind.as_mut().unwrap().spent = Some(terrorist::Spent::Surrendered);
            }
        }
        let began = sim.npcs[0].pos;
        for _ in 0..40 {
            sim.tick(&[Input::default()], TICK);
        }
        assert!((sim.npcs[0].pos[0] - began[0]).abs() < 0.5, "{what}: {began:?} {:?}", sim.npcs[0].pos);
    }
}

#[test]
fn an_operative_at_work_is_not_stepped() {
    for what in ["at nothing", "reloading", "stunned", "holding a charge"] {
        let Some(mut sim) = room(&[]) else { return };
        sim.players[0].ai_played = true;
        for _ in 0..30 {
            sim.tick(&[Input::default()], TICK);
        }
        match what {
            "reloading" => sim.players[0].reload_until = Some(sim.time + 100.0),
            "stunned" => sim.players[0].stunned_until = sim.time + 100.0,
            "holding a charge" => sim.gadgets.set_hold(0, Some(crate::gadget::Hold { target: crate::gadget::Target::Object(0), elapsed: 0.0, duration: 100.0 })),
            _ => {}
        }
        let still = sim.standing_at(Actor::Player(0)).map(|(_, still)| still);
        assert_eq!(still, Some(what == "at nothing"), "{what}");
    }
}

/// The worst tick of fifty men along one wall, each with a gun through it: printed, not judged
#[test]
#[ignore]
fn fifty_men_along_one_wall() {
    for on in [false, true] {
        let mut sim = row(50, 75.0).unwrap();
        sim.body_clearance = on;
        let mut ms: Vec<f32> = (0..600).map(|_| {
            let started = std::time::Instant::now();
            sim.tick(&[Input::default()], TICK);
            started.elapsed().as_secs_f32() * 1000.0
        }).collect();
        let mean = ms.iter().sum::<f32>() / ms.len() as f32;
        ms.sort_by(f32::total_cmp);
        println!("fifty men, rule {on}: mean {mean:.2} ms, p99 {:.2} ms, worst {:.2} ms", ms[594], ms[599]);
    }
}

/// A wall across `x` with a slit for the line through `from` along -x to pass: it stands between a limb past it and
/// the man's body, and not in that round's way
fn slit(x: f32, from: V3) -> [(V3, V3); 4] {
    let (y, z) = (from[1], from[2]);
    let wall = |y0: f32, y1: f32, z0: f32, z1: f32| ([x, y0, z0], [x + 1.0, y1, z1]);
    [wall(0.0, y - 0.5, -300.0, 300.0), wall(y + 0.5, 300.0, -300.0, 300.0), wall(y - 0.5, y + 0.5, -300.0, z - 0.5), wall(y - 0.5, y + 0.5, z + 0.5, 300.0)]
}

#[test]
fn a_terrorist_is_never_stepped_off_the_cover_he_ran_to() {
    let Some(mut sim) = room(&[]) else { return };
    sim.npcs[0].mind = Some(terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 1.0, crate::sim::aim::MP5K, 30, 3));
    let run = terrorist::CoverRun { to: [30.0, 0.0, 0.0], point: None, crouch: false, cover: false, until: 1e9, there: None };
    sim.npcs[0].mind.as_mut().unwrap().cover_run = Some(run);
    let step = |sim: &Sim| sim.place_will_do(Actor::Npc(0), [0.0; 3], [-20.0, 0.0], [0.0; 3]);
    assert_eq!(step(&sim), Err("off the place he was sent to"));
    sim.npcs[0].mind.as_mut().unwrap().cover_run = None;
    assert_eq!(step(&sim), Ok(()));
}

/// A row of `count` men, each with a gun or an arm through one wall
fn row(count: usize, spread: f32) -> Option<Sim> {
    let at = farthest(&room(&[])?, Actor::Npc(0));
    let wall = at[0] - 20.0;
    let mut sim = room(&[([wall, 0.0, -1900.0], [wall + 2.0, 300.0, 1900.0])])?;
    let one = sim.npcs[0].clone();
    for k in 1..count {
        let mut n = one.clone();
        n.pos = [0.0, 0.0, -1800.0 + spread * k as f32];
        sim.npcs.push(n);
    }
    sim.npcs[0].pos = [0.0, 0.0, -1800.0];
    sim.players[0].player.pos = [-1500.0, 0.0, 0.0];
    Some(sim)
}

#[test]
fn a_few_men_a_tick_look_for_a_place_and_every_one_gets_his_turn() {
    let Some(mut sim) = row(12, 150.0) else { return };
    sim.body_clearance = true;
    let moved = |sim: &Sim| sim.npcs.iter().filter(|n| n.pos[0] < -0.5).count();
    for _ in 0..2 {
        sim.tick(&[Input::default()], TICK);
    }
    assert!(moved(&sim) <= 4, "{} in two ticks", moved(&sim));
    for _ in 0..90 {
        sim.tick(&[Input::default()], TICK);
    }
    assert_eq!(moved(&sim), 12);
}

#[test]
fn a_shin_that_the_knee_sees_round_a_post_is_not_past_it() {
    let Some(mut sim) = room(&[]) else { return };
    // A post's end between the hips and the shin, which the leg goes round to one side
    sim.world = CollisionWorld::floor_with_boxes(0.0, 2000.0, &[([15.0, 0.0, -300.0], [16.0, 300.0, 8.0])]);
    let hips = [0.0, 90.0, 0.0];
    let up = [hips, [0.0, 120.0, 0.0], [0.0, 140.0, 0.0], [0.0, 160.0, 0.0]];
    let point = [50.0, 20.0, 0.0];
    assert!(sim.past_wall([0.0; 3], &[up, [hips; 4], [hips; 4]], point).is_some(), "with no leg it is past the post");
    let leg = [hips, [0.0, 85.0, 10.0], [30.0, 50.0, 30.0], [30.0, 10.0, 30.0]];
    assert!(sim.past_wall([0.0; 3], &[up, leg, [hips; 4]], point).is_none());
}

#[test]
fn the_body_goes_on_to_the_knees_and_the_feet_by_the_rigs_bones() {
    let Some(sim) = room(&[]) else { return };
    let chain = sim.living(Actor::Npc(0)).unwrap().chain;
    for leg in [chain[1], chain[2]] {
        assert!(leg[2][1] < leg[0][1] - 20.0 && leg[3][1] < leg[2][1] - 20.0, "{leg:?}");
    }
}

#[test]
fn a_terrorist_is_stepped_only_in_a_plain_state() {
    let Some(mut sim) = room(&[]) else { return };
    sim.npcs[0].mind = Some(terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 1.0, crate::sim::aim::MP5K, 30, 3));
    let plain = sim.npcs[0].clone();
    let still = |s: &Sim| s.standing_at(Actor::Npc(0)).map(|(_, still)| still);
    assert_eq!(still(&sim), Some(true), "plain");
    let cases: [(&str, fn(&mut characters::Npc)); 6] = [
        ("picking a lock", |n| n.mind.as_mut().unwrap().lock_pick = Some((0, 5.0))),
        ("at work", |n| n.mind.as_mut().unwrap().doing = Some(terrorist::Doing::Work { until: 100.0 })),
        ("waiting on his way at a door", |n| n.mind.as_mut().unwrap().path = vec![([100.0, 0.0, 0.0], None)]),
        ("after a man", |n| n.mind.as_mut().unwrap().target = Some(0)),
        ("sitting", |n| n.stance = Some(Stance::Sit)),
        ("reloading his gun", |n| n.mind.as_mut().unwrap().reload_until = Some(100.0)),
    ];
    for (what, set) in cases {
        sim.npcs[0] = plain.clone();
        set(&mut sim.npcs[0]);
        assert_eq!(still(&sim), Some(false), "{what}");
    }
    // A gun up at a noise, with nobody to shoot at, does not keep him in the wall
    sim.npcs[0] = plain.clone();
    sim.npcs[0].aiming = true;
    assert_eq!(still(&sim), Some(true), "his gun up at no one");
    // A character with no mind of his own goes by the gun
    sim.npcs[0].mind = None;
    assert_eq!(still(&sim), Some(false), "a mindless one's gun up");
}

#[test]
fn an_operative_is_stepped_only_in_a_plain_state() {
    let Some(mut sim) = room(&[]) else { return };
    sim.players[0].ai_played = true;
    for _ in 0..30 {
        sim.tick(&[Input::default()], TICK);
    }
    let still = |s: &Sim| s.standing_at(Actor::Player(0)).map(|(_, still)| still);
    assert_eq!(still(&sim), Some(true), "plain");
    sim.players[0].equipped_grenade = true;
    assert_eq!(still(&sim), Some(false), "a grenade in his hand");
    sim.players[0].equipped_grenade = false;
    sim.players[0].gun_trigger = true;
    assert_eq!(still(&sim), Some(false), "firing");
    sim.players[0].gun_trigger = false;
    sim.sent_to(0, clearance::Told { places: Vec::new(), aims: true });
    assert_eq!(still(&sim), Some(false), "aiming");
}

#[test]
fn a_man_is_not_stepped_nearer_a_leaf_that_could_touch_him() {
    let Some(mut sim) = room(&[]) else { return };
    // A low leaf beside him, under the middle of a man, which a ray at that height passes over
    sim.world = CollisionWorld::floor_with_door(0.0, 2000.0, &[], ([-30.0, 0.0, -30.0], [-26.0, 40.0, 30.0]));
    sim.door_states = vec![crate::door::DoorState::default()];
    let step = |sim: &Sim, to: f32| sim.place_will_do(Actor::Npc(0), [0.0; 3], [to, 0.0], [0.0; 3]);
    assert_eq!(step(&sim, -5.0), Err("near a leaf"));
    assert_eq!(step(&sim, 5.0), Ok(()), "away from it");
    // While it swings, not even away
    sim.door_states[0].opening = true;
    sim.door_states[0].open = 0.5;
    assert_eq!(step(&sim, 5.0), Err("near a leaf"));
}

#[test]
fn a_man_is_not_stepped_where_the_eyes_of_his_lean_would_see_another_man() {
    let Some(mut sim) = room(&[]) else { return };
    sim.npcs[0].mind = Some(terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 1.0, crate::sim::aim::MP5K, 30, 3));
    sim.npcs[0].pos = [0.0, 0.0, 3000.0];
    sim.players[0].player.pos = [0.0; 3];
    sim.players[0].peek = Some(crate::sim::peek::Peek { right: true, crouched: false, frame: 15.0, returning: false });
    let eye = sim.eye(0);
    assert!(eye[0].hypot(eye[2]) > 10.0, "he does not lean: {eye:?}");
    // A thin post on the line from where his leaning eyes will be, four units toward +x, to the other's
    let from = [eye[0] + 4.0, eye[1], eye[2]];
    let mut step = |far: f32, to_the_last: bool| {
        sim.operative_sight = to_the_last;
        sim.npcs[0].pos = [0.0, 0.0, far];
        let to = sim.npc_eye(&sim.npcs[0]);
        let mid = [(from[0] + to[0]) / 2.0, (from[2] + to[2]) / 2.0];
        sim.world = CollisionWorld::floor_with_boxes(0.0, 5000.0, &[([mid[0] - 0.7, 0.0, mid[1] - 0.5], [mid[0] + 0.7, 400.0, mid[1] + 0.5])]);
        assert!(sim.sees(eye, to), "{far}");
        sim.sight_kept(Actor::Player(0), [0.0; 3], [4.0, 0.0])
    };
    assert_eq!(step(3000.0, false), Err("changes who he sees"));
    assert_eq!(step(3600.0, false), Ok(()), "past his sight");
    assert_eq!(step(3600.0, true), Err("changes who he sees"), "sight with no end to it");
}

#[test]
fn a_step_stops_at_the_part_of_it_that_changes_what_he_sees() {
    let Some(mut sim) = stepping() else { return };
    let began = sim.npcs[0].pos;
    sim.npcs[0].mind = Some(terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 3000.0, crate::sim::aim::MP5K, 30, 3));
    sim.players[0].player.pos = [began[0], 0.0, 600.0];
    // A screen that hides the other from here and not from two on
    let edge = began[0] - 0.75;
    let wall = began[0] + farthest(&sim, Actor::Npc(0))[0] - began[0];
    sim.world = CollisionWorld::floor_with_boxes(0.0, 3000.0, &[([edge, 0.0, 300.0], [edge + 300.0, 400.0, 301.0]), ([wall - 30.0, 0.0, -100.0], [wall - 28.0, 300.0, 100.0])]);
    for _ in 0..40 {
        sim.tick(&[Input::default()], TICK);
    }
    assert!(sim.npcs[0].pos[0] > began[0] - 2.0, "{began:?} {:?}", sim.npcs[0].pos);
}

#[test]
fn a_sniper_at_the_edge_of_his_post_is_not_stepped_off_it() {
    let edge = crate::sim::squad::team::SNIPE_PLACED - 0.5;
    let Some((mut sim, _)) = wall_through_arm(Actor::Npc(0), room) else { return };
    let mut mind = terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 1.0, crate::sim::aim::MP5K, 30, 3);
    mind.test_snipe_post([edge, 0.0, 0.0]);
    sim.npcs[0].mind = Some(mind);
    sim.body_clearance = true;
    for _ in 0..(10.0 / TICK) as usize {
        sim.tick(&[Input::default()], TICK);
    }
    let n = &sim.npcs[0];
    assert!(n.mind.as_ref().unwrap().test_at_post([n.pos[0], n.floor, n.pos[2]]), "{:?}", n.pos);
    assert!(n.pos[0].abs() < 0.5 && !n.walking, "{:?}", n.pos);
}
