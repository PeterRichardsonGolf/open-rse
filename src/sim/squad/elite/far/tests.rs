use std::rc::Rc;

use super::super::{RainbowAi, Switches};
use super::*;
use crate::collision::{CollisionWorld, Params, Player};
use crate::map::FlashSpace;
use crate::mission::{Difficulty, Stance};
use crate::sim::aim::MP5K;
use crate::sim::characters::Npc;
use crate::sim::squad::tests::{HUMAN, terrorist_at};
use crate::sim::squad::{Navigation, Squad};
use crate::sim::terrorist::Mind;
use crate::sim::{Event, Input, Sim, TICK};

type V3 = [f32; 3];

/// How many times longer than the demo room the lane is: 300 m
const LONG: f32 = 30.0;
/// The mission sight of the lane's tests: 50 m
pub(in crate::sim::squad::elite) const M: f32 = 5000.0;
/// Where the member stands, at one end of the lane, looking along it
pub(in crate::sim::squad::elite) const FROM: V3 = [-14000.0, 0.0, 0.0];

pub(in crate::sim::squad::elite) fn gun() -> Rc<crate::weapon::Weapon> {
    let text = "ST_EQP_TEST\n\"inv.rsb\"\n\"act.rsb\"\n30\n800\n1\t1\t1\t1\n\"s.wav\"\n\"3.wav\"\n\"b.wav\"\n\"r.wav\"\n\"m.wav\"\n\"sh.wav\"\n\"subgun\"\n\"subgun\"\n\"subgun\"\n\"rsw_test.qob\"\n0.00\t-55.00\t11.00\n\"9mmP(FMJ)\"\n1.90\n2.41\n6.04\n8.62\n14.83\n0.75\n2.5\n1.37\n0.18\n1\n1.25\n0\n23\n\"original cross\"\n";
    Rc::new(crate::weapon::parse(text).unwrap())
}

/// The demo room drawn out into a lane, its one room under the open sky or not, with `n` elite members
pub(in crate::sim::squad::elite) fn lane(n: usize, open: bool) -> (Sim, Squad) {
    let mut level = crate::demo::map();
    for object in &mut level.geometries.objects {
        for v in &mut object.vertices {
            v.x *= LONG;
        }
        for data in &mut object.object_datas {
            for face in &mut data.faces.normals {
                if face.x != 0.0 {
                    face.distance_origin_to_face *= LONG;
                }
            }
        }
    }
    let room = &mut level.rooms.rooms[0];
    room.flash_space = if open { FlashSpace::Open } else { FlashSpace::Enclosed };
    let aabb = &mut room.sherman_levels[0].tm_with_aabb[0].aabb;
    (aabb[0], aabb[3]) = (aabb[0] * LONG, aabb[3] * LONG);
    let level = Rc::new(level);
    let world = CollisionWorld::from_map(&level, Params::default());
    let config = crate::sim::Config { magazine: 30, ammo: 30, reserve: 90, grenades: 0, speed_scale: 1.0, seed: 1, culling: false };
    let mut sim = Sim::new(level, world, config, None, Vec::new());
    (sim.god, sim.respawn, sim.sight, sim.smart_aim) = (true, false, M, true);
    assert_eq!(sim.add_player([FROM[0] - 100.0, 0.0, 200.0]), Some(HUMAN));
    let mut squad = Squad::new(Some(Navigation::for_map(&sim, "demo", None)));
    let spots: Vec<V3> = (0..n).map(|i| [FROM[0] - 100.0 - 90.0 * i as f32, 0.0, -200.0]).collect();
    assert_eq!(squad.enlist(&mut sim, HUMAN, &spots, n).len(), n);
    sim.arm(HUMAN, &[(gun(), 3)]);
    for m in squad.members() {
        sim.arm(m.slot, &[(gun(), 3)]);
    }
    squad.set_ai(RainbowAi::Elite, 3);
    squad.tick(&mut sim, HUMAN, Input::default());
    (sim, squad)
}

/// A terrorist that sees nothing, `d` units on from `FROM`, off the lane's middle by `aside`
pub(in crate::sim::squad::elite) fn silent_at(d: f32, aside: f32) -> Npc {
    let mut n = terrorist_at([FROM[0] + d, 0.0, aside]);
    n.mind = Some(Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 0.0, MP5K, 30, 3));
    n
}

/// Member `k` put at `FROM` facing down the lane
fn place(sim: &mut Sim, squad: &mut Squad, k: usize) -> usize {
    let slot = squad.members()[k].slot;
    sim.players[slot].player = Player::new(FROM);
    sim.players[slot].peek = None;
    (sim.players[slot].moved_speed, sim.players[slot].player.crouched) = (0.0, false);
    let yaw = crate::net::bot::yaw_of([1.0, 0.0, 0.0]);
    squad.elite.as_mut().unwrap().minds[k].gunner.face_now(yaw, 0.0);
    slot
}

/// Senses for `seconds`, and what member 0 then has noticed beyond today's reach
fn watch(sim: &mut Sim, squad: &mut Squad, seconds: f32) -> Vec<usize> {
    for _ in 0..(seconds / TICK).round() as usize {
        squad.ticks += 1;
        sim.time += TICK;
        super::super::sense::sense(squad, sim, HUMAN);
    }
    squad.elite.as_ref().unwrap().minds[0].sense.far.iter().filter(|f| f.noticed).map(|f| f.npc).collect()
}

/// Whether a member standing still has a standing, still terrorist `d` units on, within 2 seconds
fn has(open: bool, difficulty: Difficulty, d: f32, set: impl Fn(&mut Sim, &mut Squad)) -> bool {
    let (mut sim, mut squad) = lane(1, open);
    sim.difficulty = difficulty;
    place(&mut sim, &mut squad, 0);
    sim.npcs = vec![silent_at(d, 0.0)];
    set(&mut sim, &mut squad);
    watch(&mut sim, &mut squad, 2.0) == [0]
}

#[test]
fn the_reach_table_by_difficulty_and_kind_of_place() {
    use Difficulty::*;
    let row = |d| [multiple(d, true, false), multiple(d, true, true), multiple(d, false, false), multiple(d, false, true)];
    assert_eq!(row(Easy), [2.0, 1.5, 1.0, 1.0]);
    assert_eq!(row(Medium), [1.5, 1.25, 1.0, 1.0]);
    assert_eq!(row(Hard), [1.0, 1.0, 1.0, 1.0]);
}

#[test]
fn the_caps_stop_the_far_reach_and_it_is_never_below_todays() {
    let none = f32::INFINITY;
    assert_eq!(limit(5000.0, 5000.0, 1.0, 1.5, none, none), (5000.0, 7500.0, "range"));
    // The factors come first, the caps last
    assert_eq!(limit(5000.0, 5000.0, 1.2, 2.0, none, none), (6000.0, 12000.0, "range"));
    assert_eq!(limit(8000.0, 8000.0, 1.0, 2.0, none, none), (8000.0, 13000.0, "130m"));
    assert_eq!(limit(5000.0, 5000.0, 1.0, 2.0, 9000.0, none), (5000.0, 9000.0, "far_clip"));
    assert_eq!(limit(5000.0, 5000.0, 1.0, 2.0, 9000.0, 8000.0), (5000.0, 8000.0, "fog"));
    // Fog thicker than the mission's sight: it stays as it is
    assert_eq!(limit(5000.0, 5000.0, 1.0, 1.5, none, 4000.0), (5000.0, 5000.0, "fog"));
    // A mission that sees less than the team's own 35 m: the far one is from the mission's, never below today's
    assert_eq!(limit(1500.0, 3500.0, 1.0, 2.0, none, none), (3500.0, 3500.0, "range"));
}

#[test]
fn the_notice_time_is_none_at_todays_reach_and_a_second_at_the_limit() {
    assert_eq!(notice_after(5000.0, 5000.0, 7500.0), 0.0);
    assert!((notice_after(6250.0, 5000.0, 7500.0) - 0.5).abs() < 1e-6);
    assert!((notice_after(7500.0, 5000.0, 7500.0) - 1.0).abs() < 1e-6);
    assert_eq!(notice_after(4000.0, 5000.0, 7500.0), 0.0);
}

#[test]
fn outdoors_the_team_sees_further_than_the_terrorists_by_difficulty() {
    let as_is = |_: &mut Sim, _: &mut Squad| {};
    assert!(has(true, Difficulty::Medium, 6500.0, as_is), "Veteran, 65 m of 75");
    assert!(!has(true, Difficulty::Medium, 7800.0, as_is), "Veteran, past 75 m");
    assert!(has(true, Difficulty::Easy, 9500.0, as_is), "Recruit, 95 m of 100");
    assert!(!has(true, Difficulty::Easy, 10500.0, as_is), "Recruit, past 100 m");
    assert!(!has(true, Difficulty::Hard, 6500.0, as_is), "hardest: the terrorists' sight");
    assert!(!has(false, Difficulty::Easy, 6500.0, as_is), "indoors: the terrorists' sight");
    assert!(!has(true, Difficulty::Easy, 6500.0, |_, sq| sq.set_switches(Switches::parse("reach").unwrap())), "switched off");
    assert!(!has(true, Difficulty::Easy, 6500.0, |sim, _| sim.far_clip = 6000.0), "past the far clip");
    assert!(!has(true, Difficulty::Easy, 6500.0, |sim, _| sim.fog_half = 6000.0), "past the fog's half");
    // A crouched terrorist is seen 0.7 as far: 105 m of the 100 m is out, 65 m of 70 m is in
    assert!(has(true, Difficulty::Easy, 6500.0, |sim, _| sim.npcs[0].stance = Some(Stance::Kneel)));
    assert!(!has(true, Difficulty::Easy, 7500.0, |sim, _| sim.npcs[0].stance = Some(Stance::Kneel)));
}

#[test]
fn a_dark_target_outdoors_is_seen_less_far() {
    let dark = |limit: f32| {
        move |sim: &mut Sim, _: &mut Squad| {
            sim.lights = Some(Rc::new(crate::lighting::Lighting::new(crate::dmp::Dmp::none(), crate::lighting::gamma_table(1.0))));
            sim.dark_below = limit;
        }
    };
    // Recruit in the dark: 1.5 times, 75 m
    assert!(has(true, Difficulty::Easy, 7000.0, dark(2.0)));
    assert!(!has(true, Difficulty::Easy, 8000.0, dark(2.0)));
    assert!(has(true, Difficulty::Easy, 8000.0, dark(0.0)), "nowhere is dark under a day sky");
}

#[test]
fn a_far_terrorist_is_noticed_only_after_the_line_has_stayed_clear() {
    let (mut sim, mut squad) = lane(1, true);
    place(&mut sim, &mut squad, 0);
    // Veteran: none at 50 m, a second at 75 m
    sim.npcs = vec![silent_at(7400.0, 0.0)];
    assert!(watch(&mut sim, &mut squad, 0.7).is_empty(), "not yet");
    assert_eq!(watch(&mut sim, &mut squad, 0.8), [0]);
    // The line lost, it starts anew
    let at = sim.npcs[0].pos;
    sim.npcs[0].pos = [at[0], at[1], 5000.0];
    assert!(watch(&mut sim, &mut squad, 0.5).is_empty());
    sim.npcs[0].pos = at;
    assert!(watch(&mut sim, &mut squad, 0.7).is_empty(), "anew");
    // Near today's reach it takes a look or so
    sim.npcs = vec![silent_at(5100.0, 0.0)];
    assert_eq!(watch(&mut sim, &mut squad, 0.6), [0]);
}

#[test]
fn a_new_far_contact_is_logged_once() {
    let (mut sim, mut squad) = lane(1, true);
    let slot = place(&mut sim, &mut squad, 0);
    sim.npcs = vec![silent_at(6500.0, 0.0)];
    squad.events.clear();
    watch(&mut sim, &mut squad, 3.0);
    let lines: Vec<String> = squad.events.iter().map(|e| e.to_json()).filter(|l| l.contains("team_sight")).collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let l = &lines[0];
    for part in [format!("\"who\":\"p{slot}\""), "\"whom\":\"n0\"".into(), "\"distance\":6500".into(), "\"reach\":7500".into(), "\"cap\":\"range\"".into()] {
        assert!(l.contains(&part), "{l} lacks {part}");
    }
}

#[test]
fn the_nearest_eight_in_view_are_looked_for_and_no_more_than_forty_lines_a_tick() {
    let (mut sim, mut squad) = lane(1, true);
    place(&mut sim, &mut squad, 0);
    sim.npcs = (0..12).map(|i| silent_at(6000.0 + 100.0 * i as f32, 30.0 * (i as f32 - 6.0))).collect();
    assert_eq!(watch(&mut sim, &mut squad, 2.0), [0, 1, 2, 3, 4, 5, 6, 7]);
    // Eight men with twelve to look for, all on one tick
    let (mut sim, mut squad) = lane(8, true);
    for k in 0..8 {
        place(&mut sim, &mut squad, k);
    }
    sim.npcs = (0..12).map(|i| silent_at(6000.0 + 100.0 * i as f32, 30.0 * (i as f32 - 6.0))).collect();
    let mut most = 0;
    for _ in 0..120 {
        squad.ticks += 1;
        sim.time += TICK;
        most = most.max(look(&mut squad, &sim));
    }
    assert!(most > 0 && most <= 40, "{most} lines in a tick");
    let every: Vec<usize> = squad.elite.as_ref().unwrap().minds.iter().map(|m| m.sense.far.iter().filter(|f| f.noticed).count()).collect();
    assert_eq!(every, [8; 8], "the rest waited, and got their turn");
}

/// The shots the members fire in `seconds`, the player doing `input`, at one silent terrorist `d` on
fn shots(sim: &mut Sim, squad: &mut Squad, seconds: f32, input: Input) -> usize {
    let mut n = 0;
    for _ in 0..(seconds / TICK).round() as usize {
        n += squad.tick(sim, HUMAN, input).iter().filter(|e| matches!(e, Event::Shot { player, .. } if *player != HUMAN)).count();
    }
    n
}

/// The lane's one member at `FROM` with the player beside him, both facing down it
fn beside(d: f32) -> (Sim, Squad, usize, Input) {
    let (mut sim, mut squad) = lane(1, true);
    let slot = place(&mut sim, &mut squad, 0);
    sim.players[HUMAN].player = Player::new([FROM[0] - 100.0, 0.0, 150.0]);
    sim.npcs = vec![silent_at(d, 0.0)];
    let mut input = Input::default();
    input.set_look(crate::net::bot::yaw_of([1.0, 0.0, 0.0]), 0.0);
    (sim, squad, slot, input)
}

#[test]
fn beyond_todays_reach_a_man_fires_only_stopped_and_low() {
    // Standing in the open: he has the contact and holds his fire
    let (mut sim, mut squad, slot, input) = beside(6500.0);
    assert_eq!(shots(&mut sim, &mut squad, 4.0, input), 0, "standing in the open");
    let mind = &squad.elite.as_ref().unwrap().minds[0];
    assert!(mind.sense.far.iter().any(|f| f.noticed) && !sim.players[slot].player.crouched, "he has it");
    // Crouched and still he fires
    let (mut sim, mut squad, slot, input) = beside(6500.0);
    let low = Input { crouch: true, ..input };
    assert!(shots(&mut sim, &mut squad, 4.0, low) > 0, "crouched");
    assert!(sim.players[slot].player.crouched);
    // Within today's reach, standing is as before
    let (mut sim, mut squad, _, input) = beside(4500.0);
    assert!(shots(&mut sim, &mut squad, 4.0, input) > 0, "inside");
}

#[test]
fn beyond_todays_reach_no_man_on_the_move_fires() {
    let (mut sim, mut squad, slot, input) = beside(7000.0);
    // The player walks on up the lane, crouched: the member follows him, low and moving
    let on = Input { crouch: true, forward: true, ..input };
    let start = sim.players[slot].player.pos;
    let mut fired_moving = 0;
    for _ in 0..(6.0 / TICK) as usize {
        let was = sim.players[slot].player.pos;
        let n = squad.tick(&mut sim, HUMAN, on).iter().filter(|e| matches!(e, Event::Shot { player, .. } if *player == slot)).count();
        if (sim.players[slot].player.pos[0] - was[0]).abs() > 0.5 {
            fired_moving += n;
        }
    }
    assert!((sim.players[slot].player.pos[0] - start[0]).abs() > 100.0, "he moved");
    assert_eq!(fired_moving, 0);
}

#[test]
fn indoors_and_on_the_hardest_nothing_changes_tick_for_tick() {
    for (open, difficulty) in [(false, Difficulty::Easy), (true, Difficulty::Hard)] {
        let go = |off: bool| {
            let (mut sim, mut squad) = lane(2, open);
            sim.difficulty = difficulty;
            if off {
                squad.set_switches(Switches::parse("reach").unwrap());
            }
            sim.npcs = vec![terrorist_at([FROM[0] + 6500.0, 0.0, 0.0]), terrorist_at([FROM[0] + 3000.0, 0.0, 100.0])];
            let mut trace = Vec::new();
            for _ in 0..240 {
                let input = Input { forward: true, ..Input::default() };
                trace.push((squad.tick(&mut sim, HUMAN, input).len(), sim.players.iter().map(|p| (p.player.pos.map(f32::to_bits), p.look, p.hp.to_bits())).collect::<Vec<_>>()));
            }
            trace
        };
        assert!(go(false) == go(true), "open {open} {difficulty:?}");
    }
}

#[test]
fn a_terrorists_reach_is_the_same_with_the_far_sight_on_and_off() {
    for off in [false, true] {
        for (d, sees) in [(3500.0, true), (6500.0, false)] {
            let (mut sim, mut squad) = lane(1, true);
            sim.difficulty = Difficulty::Easy;
            if off {
                squad.set_switches(Switches::parse("reach").unwrap());
            }
            let slot = place(&mut sim, &mut squad, 0);
            sim.players[HUMAN].active = false;
            let mut n = terrorist_at([FROM[0] + d, 0.0, 0.0]);
            n.yaw = -crate::net::bot::yaw_of([-1.0, 0.0, 0.0]);
            n.mind = Some(Mind::new(crate::mission::Alertness::Alert, 0.4, 0.3, M, MP5K, 30, 3));
            sim.npcs = vec![n];
            for _ in 0..90 {
                squad.tick(&mut sim, HUMAN, Input::default());
            }
            assert_eq!(sim.npcs[0].mind.as_ref().unwrap().target == Some(slot), sees, "off {off}, at {d}");
        }
    }
}
