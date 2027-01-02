use super::super::sense::hear;
use super::super::{RainbowAi, Switches};
use super::*;
use crate::equipment::GrenadeDef;
use crate::grenade::Grenade;
use crate::net::bot::{angle_between, horizontal, yaw_of};
use crate::sim::squad::Navigation;
use crate::sim::squad::tests::{HUMAN, level, room, run, stand};
use crate::sim::{Actor, Event, Occupant};
use std::rc::Rc;

/// rm05 with the part `react` and the watching `watch` on or off, and only its farthest terrorist (it shoots no one: the shots below are made up), three
/// elite members following the player at its first spawn
fn rm05_elite(react: bool, watch: bool) -> Option<(Sim, Squad)> {
    let (mut sim, spawns) = level("rm05")?;
    // These lines are measured with the team's doors opening at the press, not after the hand's work
    sim.operating_door = false;
    let start = sim.players[HUMAN].player.pos;
    let far = (0..sim.npcs.len()).filter(|&i| sim.npcs[i].mind.is_some()).max_by(|&i, &j| flat(sim.npcs[i].pos, start).total_cmp(&flat(sim.npcs[j].pos, start)))?;
    sim.npcs = vec![sim.npcs[far].clone()];
    let mut squad = Squad::new(Some(Navigation::for_map(&sim, "data/map/rm05/rm05.map", None)));
    assert_eq!(squad.enlist(&mut sim, HUMAN, &spawns, 3).len(), 3);
    squad.set_ai(RainbowAi::Elite, 5);
    squad.switches = Switches { react, watch, ..Switches::default() };
    Some((sim, squad))
}

fn put(sim: &mut Sim, at: V3, fuse: f32, def: Option<GrenadeDef>) {
    let grenade = Grenade { pos: at, vel: [0.0; 3], fuse, spin: 0.0, at_rest: true };
    sim.thrown.push(Thrown { grenade, owner: HUMAN, by: Occupant { slot: HUMAN, joined: 0 }, side: None, def: def.map(Rc::new), room: None, flying: Default::default() });
}

/// A way (a unit vector) from which a shot would pass through member 0's head along a line that
/// is open, and that he does not face at any time in the 1.5 s after the first second: found
/// from a run with nothing done (the runs are the same until the shot)
fn open_way() -> Option<V3> {
    let (mut sim, mut squad) = rm05_elite(false, false)?;
    run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
    let m = squad.members()[0].slot;
    let eye = sim.eye(m);
    let mut facings = vec![squad.elite_view().expect("elite").minds()[0].facing().0];
    run(&mut sim, &mut squad, 1.5, stand, |_, sq| facings.push(sq.elite_view().expect("elite").minds()[0].facing().0));
    (0..24).map(|a| horizontal(a as f32 * 15.0)).find(|w| {
        let back = [eye[0] + w[0] * 1000.0, eye[1], eye[2] + w[2] * 1000.0];
        ray_clear(&sim, eye, back) && facings.iter().all(|&f| angle_between(f, yaw_of(*w)).abs() > 60.0)
    })
}

/// A shot from a shooter no one sees, along an open line through member 0's head: what he does
/// about it in the next 1.5 s. Whether his line to the point a thousand back along it is blocked
/// at the end, and the angle between where he faces and where it came from.
fn unseen_shot(react: bool, watch: bool) -> Option<(bool, f32)> {
    // No level data: no way is found, and nothing is checked
    rm05_elite(false, false)?;
    let w = open_way().expect("a line open to the member that he does not face");
    let (mut sim, mut squad) = rm05_elite(react, watch)?;
    run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
    let m = squad.members()[0].slot;
    let eye = sim.eye(m);
    let back = [eye[0] + w[0] * 1000.0, eye[1], eye[2] + w[2] * 1000.0];
    assert!(ray_clear(&sim, eye, back), "the line is open");
    let shot = vec![Event::CharacterShot { npc: 0, start: [eye[0] + w[0] * 600.0, eye[1], eye[2] + w[2] * 600.0], end: [eye[0] - w[0] * 400.0, eye[1], eye[2] - w[2] * 400.0] }];
    hear(&mut squad, &sim, HUMAN, &shot);
    run(&mut sim, &mut squad, 1.5, stand, |_, _| {});
    let blocked = !ray_clear(&sim, sim.eye(m), back);
    let off = angle_between(squad.elite_view().expect("elite").minds()[0].facing().0, yaw_of(w)).abs();
    println!("unseen shot, react {react}, watch {watch}: line blocked {blocked}, facing {off:.0} degrees off the shot");
    Some((blocked, off))
}

/// The part alone: the watching, which looks toward where a shot came from by itself, is off
#[test]
fn hit_by_an_unseen_shooter_a_member_leaves_the_line_and_faces_it() {
    let Some((blocked, off)) = unseen_shot(true, false) else { return };
    assert!(blocked || off <= 20.0, "still in the line ({blocked}) and {off:.0} degrees off the shot");
}

#[test]
fn without_the_part_a_member_stays_in_the_line_and_does_not_turn() {
    let Some((blocked, off)) = unseen_shot(false, false) else { return };
    assert!(!blocked && off > 20.0, "blocked {blocked}, {off:.0} degrees off the shot");
}

/// With everything on (the watching turns him to a shot's place as well)
#[test]
fn with_every_part_on_he_leaves_the_line_or_faces_it_too() {
    let Some((blocked, off)) = unseen_shot(true, true) else { return };
    assert!(blocked || off <= 20.0, "still in the line ({blocked}) and {off:.0} degrees off the shot");
}

/// A live frag with 3 s to burn lying 150 from member 0: how far he is from it at the last tick
/// before it goes off, the reach of its blast, and whether a wall then stops the blast short of him
fn frag_near(react: bool) -> Option<(f32, f32, bool)> {
    let (mut sim, mut squad) = rm05_elite(react, true)?;
    run(&mut sim, &mut squad, 1.0, stand, |_, _| {});
    let m = squad.members()[0].slot;
    let feet = sim.players[m].player.pos;
    // The nearest compass point 150 off that has floor under it
    let at = (0..24)
        .map(|a| horizontal(a as f32 * 15.0))
        .find_map(|w| {
            let (x, z) = (feet[0] + w[0] * 150.0, feet[2] + w[2] * 150.0);
            sim.world.ground_at(x, z, feet[1] + 40.0).filter(|y| (y - feet[1]).abs() < 30.0).map(|y| [x, y + 10.0, z])
        })
        .expect("floor 150 from the member");
    put(&mut sim, at, 3.0, None);
    let radius = view_of(&sim, &sim.thrown[0]).expect("a frag's view").radius;
    let mut last = dist3(feet, at);
    let mut covered = false;
    for _ in 0..(5.0 / crate::sim::TICK) as usize {
        let input = stand(&sim);
        squad.tick(&mut sim, HUMAN, input);
        if sim.thrown.is_empty() {
            break;
        }
        last = dist3(sim.players[m].player.pos, at);
        covered = !frag_reaches(&sim, &sim.thrown[0], m);
    }
    println!("frag, react {react}: {last:.0} from it at the blast, which reaches {radius:.0}; behind cover {covered}");
    Some((last, radius, covered))
}

#[test]
fn a_live_frag_near_a_member_sends_it_away_before_the_blast() {
    let Some((last, radius, covered)) = frag_near(true) else { return };
    assert!(last > radius || covered, "{last:.0} from it in the open, the blast reaches {radius:.0}");
}

#[test]
fn without_the_part_a_member_stays_by_the_frag() {
    let Some((last, radius, _)) = frag_near(false) else { return };
    assert!(last < radius, "{last:.0} from it, the blast reaches {radius:.0}");
}

/// The demo room with one elite member and a grenade of `def` lying `from` units from him along
/// his facing: how far his facing is from the way to it after `secs`, where he stood and where he
/// stands
fn grenade_in_the_demo_room(react: bool, def: Option<GrenadeDef>, from: f32, secs: f32) -> (f32, V3, V3) {
    let (mut sim, mut squad) = room(1);
    squad.set_ai(RainbowAi::Elite, 3);
    squad.switches = Switches { react, ..Switches::default() };
    run(&mut sim, &mut squad, 0.5, stand, |_, _| {});
    let m = squad.members()[0].slot;
    let feet = sim.players[m].player.pos;
    let facing = squad.elite_view().expect("elite").minds()[0].facing().0;
    let w = horizontal(facing);
    let at = [feet[0] + w[0] * from, feet[1] + 10.0, feet[2] + w[2] * from];
    put(&mut sim, at, 3.0, def);
    run(&mut sim, &mut squad, secs, stand, |_, _| {});
    let now = squad.elite_view().expect("elite").minds()[0].facing().0;
    (angle_between(now, yaw_of(w)).abs(), feet, sim.players[m].player.pos)
}

#[test]
fn a_flash_near_a_member_turns_him_away_from_it() {
    let (off, ..) = grenade_in_the_demo_room(true, Some(GrenadeDef::flashbang()), 200.0, 1.0);
    assert!(off > 120.0, "{off:.0} degrees off the flash");
    let (off, ..) = grenade_in_the_demo_room(false, Some(GrenadeDef::flashbang()), 200.0, 1.0);
    assert!(off < 60.0, "with the part off he still faces it: {off:.0}");
}

#[test]
fn a_smoke_grenade_is_no_danger() {
    let (_, feet, now) = grenade_in_the_demo_room(true, Some(GrenadeDef::smoke()), 100.0, 1.0);
    assert!(flat(feet, now) < 60.0, "he moved {:.0}", flat(feet, now));
}

#[test]
fn a_frag_in_the_demo_room_sends_the_member_away_from_it() {
    let (_, feet, now) = grenade_in_the_demo_room(true, None, 150.0, 1.5);
    let (_, _, off) = grenade_in_the_demo_room(false, None, 150.0, 1.5);
    assert!(flat(feet, now) > 100.0, "he moved only {:.0}", flat(feet, now));
    assert!(flat(feet, off) < 60.0, "with the part off he moved {:.0}", flat(feet, off));
}

#[test]
fn the_reaction_is_an_evade_and_ends_when_the_threat_does() {
    let (mut sim, mut squad) = room(1);
    squad.set_ai(RainbowAi::Elite, 3);
    run(&mut sim, &mut squad, 0.5, stand, |_, _| {});
    let m = squad.members()[0].slot;
    let feet = sim.players[m].player.pos;
    put(&mut sim, [feet[0] + 100.0, feet[1] + 10.0, feet[2]], 3.0, None);
    let mut seen = Vec::new();
    run(&mut sim, &mut squad, 1.0, stand, |_, sq| seen.push(sq.elite_view().expect("elite").minds()[0].held.map(|h| h.what)));
    assert!(seen.contains(&Some(Behaviour::Evade)));
    run(&mut sim, &mut squad, 3.0, stand, |_, _| {});
    assert!(sim.thrown.is_empty());
    run(&mut sim, &mut squad, 2.0, stand, |_, _| {});
    assert_ne!(squad.elite_view().expect("elite").minds()[0].held.map(|h| h.what), Some(Behaviour::Evade));
}

/// The demo room with one elite member, settled: the squad, the sim and his feet
fn one_in_the_demo_room() -> (Sim, Squad, V3) {
    let (mut sim, mut squad) = room(1);
    squad.set_ai(RainbowAi::Elite, 3);
    run(&mut sim, &mut squad, 0.5, stand, |_, _| {});
    let feet = sim.players[squad.members()[0].slot].player.pos;
    (sim, squad, feet)
}

#[test]
fn a_frag_still_in_the_air_sends_no_one_running_and_one_landed_does() {
    let (mut sim, squad, feet) = one_in_the_demo_room();
    put(&mut sim, [feet[0] + 150.0, feet[1] + 60.0, feet[2]], 3.0, None);
    sim.thrown[0].grenade.at_rest = false;
    sim.thrown[0].grenade.vel = [0.0, -100.0, 400.0];
    assert!(grenade_reaction(&squad, &sim, 0, false).is_none(), "it is still flying");
    sim.thrown[0].grenade.at_rest = true;
    sim.thrown[0].grenade.vel = [0.0; 3];
    assert!(matches!(grenade_reaction(&squad, &sim, 0, false), Some(Reaction::Flee { .. })), "it has landed by him");
}

#[test]
fn a_frag_behind_a_wall_sends_no_one_running() {
    let (mut sim, squad, feet) = one_in_the_demo_room();
    let eye = [feet[0], feet[1] + 100.0, feet[2]];
    let (w, wall) = (0..24)
        .map(|a| horizontal(a as f32 * 15.0))
        .find_map(|w| sim.world.blast_hit(eye, w, 400.0).map(|h| (w, h.dist)))
        .expect("a wall near the member");
    put(&mut sim, [eye[0] + w[0] * (wall + 60.0), eye[1], eye[2] + w[2] * (wall + 60.0)], 3.0, None);
    assert!(grenade_reaction(&squad, &sim, 0, false).is_none(), "the wall {wall:.0} off stops the blast");
}

#[test]
fn a_frag_behind_a_door_sends_a_man_running_only_where_its_blast_would_reach_him() {
    use crate::door::{Breaking, Toughness};
    for (toughness, reaches) in [(Toughness::Heavy, true), (Toughness::Indestructible, false)] {
        let world = crate::collision::CollisionWorld::floor_with_door(0.0, 3000.0, &[], ([-50.0, 0.0, -2.0], [50.0, 200.0, 2.0]));
        let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(Rc::new(crate::demo::map()), world, config, None, Vec::new());
        sim.add_player([0.0, 0.0, 60.0]);
        sim.blast_rules = true;
        sim.door_breaking = vec![Breaking { toughness, half_thin: 2.0, scale: (1.0, 25.0), ..Breaking::default() }];
        put(&mut sim, [0.0, 0.0, -60.0], 1.0, None);
        assert_eq!(frag_reaches(&sim, &sim.thrown[0], 0), reaches, "{toughness:?}");
    }
}

/// The leaf is just high enough to cover a man from the grenade's centre, not from where its blast starts
#[test]
fn a_man_runs_from_a_frag_whose_blast_clears_the_door_that_hides_its_centre() {
    let Some((sim, _)) = crate::sim::frag_doors_tests::made_with(crate::door::Toughness::Indestructible, "met", 45.0) else { return };
    let mut sim = sim;
    let at = [0.0, 20.0, -20.0];
    put(&mut sim, at, 3.0, None);
    let head = sim.blast_samples(Actor::Player(0))[0];
    assert!(!sim.frag_clear("Grenade", None, at, head), "from the centre the leaf hides him");
    assert!(sim.frag_clear("Grenade", None, [at[0], at[1] + crate::grenade::BLAST_SOUND_ABOVE, at[2]], head));
    assert!(frag_reaches(&sim, &sim.thrown[0], 0));
}
