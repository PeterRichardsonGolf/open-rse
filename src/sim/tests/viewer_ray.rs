//! A man's sight stops where his own bullet stops (`Sim::viewer_ray`).

use std::path::Path;

use super::tests::standing_places;
use super::*;

/// A level as the game builds it with no mission file of its own, with one man at `at`
fn level_with_a_man(map: &str, at: V3) -> Option<Sim> {
    let model = "data/character/team_hrt/blue_M_a.CRP";
    if !Path::new(map).exists() || !Path::new(model).exists() {
        assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and {map} or {model} is missing");
        println!("skipped: no {map}");
        return None;
    }
    let setup = crate::net::proto::Setup { map: map.to_string(), model: model.to_string(), mission: None, respawn: false, ..crate::net::lab::demo_setup() };
    let mut sim = crate::net::setup::build_sim(&setup).expect("the level builds");
    sim.load_ladder_walls();
    assert_eq!(sim.add_player(at), Some(0));
    Some(sim)
}

fn towards(a: V3, b: V3) -> (V3, f32) {
    let d = dist3(a, b);
    (unit3([b[0] - a[0], b[1] - a[1], b[2] - a[2]]), d)
}

/// Whether the man in `slot`, eyes at `eye`, sees the man in `other` at `to`: the terrorists' sight and his own bullet
fn sees_man(sim: &Sim, slot: usize, eye: V3, other: usize, to: V3) -> bool {
    let rooms = |s: usize| sim.line_rooms(sim.players[s].player.pos, sim.players[s].current_room);
    let theirs = rooms(other);
    sim.sees_clear_in(eye, &rooms(slot), to, &theirs) && sim.own_round_reaches(Shooter::Player(slot), eye, to, &theirs)
}

const P15_FEET: V3 = [22489.0, 28767.0, 28229.0];
const P15_EYE: V3 = [22491.0, 28917.0, 28304.0];
const N4_FEET: V3 = [25861.0, 29056.0, 26700.0];
const N4_EYE: V3 = [25861.0, 29206.0, 26700.0];
const N4_LOOKS_AT: V3 = [22459.0, 28884.0, 28178.0];

/// RM15's big rock, where rooms 500, 502 and 507 overlap: a bullet from either man stops at it, and only with the rule
/// does that hide them from each other
#[test]
fn a_man_behind_the_big_rock_is_not_seen_from_either_side() {
    let Some(mut sim) = level_with_a_man("data/map/rm15/rm15.map", P15_FEET) else { return };
    assert_eq!(sim.add_player(N4_FEET), Some(1));
    sim.world.leaves = true;
    for _ in 0..5 {
        sim.tick(&[Input::default(), Input::default()], TICK);
    }
    let ways = [(0, P15_EYE, 1, [N4_FEET[0], N4_FEET[1] + 117.0, N4_FEET[2]]), (1, N4_EYE, 0, N4_LOOKS_AT)];
    for (slot, eye, other, to) in ways {
        sim.viewer_ray = false;
        assert!(sees_man(&sim, slot, eye, other, to), "seen without the rule, by {slot}");
        sim.viewer_ray = true;
        assert!(!sees_man(&sim, slot, eye, other, to), "seen through the rock, by {slot}");
    }
}

/// The same two men with a line that is truly open: seen, and the bullet along it hits
#[test]
fn a_man_in_the_open_by_the_rock_is_seen_and_hit() {
    let Some(mut sim) = level_with_a_man("data/map/rm15/rm15.map", P15_FEET) else { return };
    assert_eq!(sim.add_player(N4_FEET), Some(1));
    sim.viewer_ray = true;
    // (the two men are of one side: his bullet hurts the other only in a game together, with friendly fire on)
    sim.coop = true;
    sim.friendly_fire = true;
    for _ in 0..5 {
        sim.tick(&[Input::default(), Input::default()], TICK);
    }
    // The first place 600 units off, round about, where the floor is and the line is open
    let at = (0..16).find_map(|k| {
        let turn = k as f32 * std::f32::consts::TAU / 16.0;
        let (x, z) = (P15_FEET[0] + 600.0 * turn.cos(), P15_FEET[2] + 600.0 * turn.sin());
        let feet = [x, sim.world.ground_at(x, z, P15_FEET[1] + 100.0)?, z];
        sim.players[1].player.pos = feet;
        let chest = [feet[0], feet[1] + 117.0, feet[2]];
        // (not one of the places where the rooms lie over one another so that a shot passes him by: none of this rule's)
        let crossed = sim.flight(P15_EYE, towards(P15_EYE, chest).0, &sim.start_rooms(Shooter::Player(0), P15_EYE));
        let flown_to = sim.line_rooms(feet, None).iter().any(|r| crossed.contains(r));
        (sees_man(&sim, 0, P15_EYE, 1, chest) && flown_to).then_some(chest)
    });
    let chest = at.expect("an open line somewhere round him");
    // (let him settle there: a man is hit where his body was last posed)
    for _ in 0..30 {
        sim.tick(&[Input::default(), Input::default()], TICK);
    }
    assert!(sees_man(&sim, 0, P15_EYE, 1, chest), "still seen");
    let mut events = Vec::new();
    sim.bullet(P15_EYE, towards(P15_EYE, chest).0, Shooter::Player(0), &mut events);
    // (hit: his vest may stop all the harm)
    assert!(events.iter().any(|e| matches!(e, Event::OperativeHit { player: 1, .. })), "the bullet along the open line missed: {events:?}");
}

/// Whether a triangle the level draws lies on the line from `a` to `b`, and the picture of one that does
fn drawn_between(sim: &Sim, a: V3, b: V3) -> Option<String> {
    let (dir, d) = towards(a, b);
    for object in sim.level.drawn().objects {
        for od in &object.object_datas {
            for &(i0, i1, i2) in &od.faces.face_indices {
                let v = [i0, i1, i2].map(|k| object.vertices.get(k as usize).map(|p| [p.x, p.y, p.z]));
                let [Some(p), Some(q), Some(r)] = v else { continue };
                if crate::combat::ray_triangle(a, dir, p, q, r).is_some_and(|t| t < d - 1.0) {
                    return Some(object.name.clone());
                }
            }
        }
    }
    None
}

/// Over six levels, random pairs of places people stand within 4000 of each other: none is seen that the viewer's own
/// bullet does not reach. Prints the counts, and what is drawn between ten of those the rule hides.
#[test]
fn nobody_is_seen_whom_the_viewers_bullet_does_not_reach() {
    let maps = ["data/map/cl01/cl01.map", "data/map/cl07/cl07.map", "data/map/rm01/rm01.map", "data/map/rm05/rm05.map", "data/map/rm15/rm15.map", "data/map/BT02/bt02.map"];
    for map in maps {
        let Some(mut sim) = level_with_a_man(map, [0.0; 3]) else { continue };
        sim.world.leaves = true;
        let spots = standing_places(&sim);
        assert!(spots.len() > 10, "{map}: {} places", spots.len());
        assert_eq!(sim.add_player(spots[0]), Some(1));
        let mut rng: u64 = 99;
        let (mut tried, mut seen, mut unreached_before, mut unreached_after) = (0, 0, 0, 0);
        let mut hidden = Vec::new();
        let (mut before_time, mut after_time) = (0.0, 0.0);
        // Seen and the point reached, but the man in no room the bullet flies through: a shot passes him by
        let mut passed_by = 0;
        while tried < 4000 {
            let a = spots[(next_rng(&mut rng) >> 33) as usize % spots.len()];
            let b = spots[(next_rng(&mut rng) >> 33) as usize % spots.len()];
            if !(100.0..4000.0).contains(&dist3(a, b)) {
                if spots.len() < 40 {
                    tried += 1;
                }
                continue;
            }
            tried += 1;
            (sim.players[0].player.pos, sim.players[1].player.pos) = (a, b);
            (sim.players[0].current_room, sim.players[1].current_room) = (None, None);
            let (eye, chest) = ([a[0], a[1] + 160.0, a[2]], [b[0], b[1] + 117.0, b[2]]);
            let (mine, theirs) = (sim.line_rooms(a, None), sim.line_rooms(b, None));
            sim.viewer_ray = true;
            let began = std::time::Instant::now();
            let old = sim.sees_clear_in(eye, &mine, chest, &theirs);
            before_time += began.elapsed().as_secs_f64();
            if !old {
                continue;
            }
            seen += 1;
            let began = std::time::Instant::now();
            let new = sim.own_round_reaches(Shooter::Player(0), eye, chest, &theirs);
            after_time += began.elapsed().as_secs_f64();
            // The viewer's own bullet, as a shot walks: from his start room, through the doorways, to the man's rooms
            let (dir, d) = towards(eye, chest);
            let crossed = sim.flight(eye, dir, &sim.start_rooms(Shooter::Player(0), eye));
            let reached = sim.world.bullet_hit_past_glass(eye, dir, d, &crossed).is_none_or(|h| h.dist >= d - 1.0);
            passed_by += usize::from(new && !theirs.iter().any(|r| crossed.contains(r)));
            unreached_before += usize::from(!reached);
            unreached_after += usize::from(new && !reached);
            if !new {
                hidden.push((a, b));
            }
        }
        println!("viewer_ray {map}: {tried} pairs, {seen} seen, unreached before {unreached_before}, after {unreached_after}, newly hidden {}, seen and passed by {passed_by}", hidden.len());
        println!("viewer_ray {map}: sight test {:.1} us a line, own round {:.1} us a line it passed", before_time / tried as f64 * 1e6, after_time / seen.max(1) as f64 * 1e6);
        for &(a, b) in hidden.iter().step_by((hidden.len() / 10).max(1)).take(10) {
            let (eye, chest) = ([a[0], a[1] + 160.0, a[2]], [b[0], b[1] + 117.0, b[2]]);
            let (dir, d) = towards(eye, chest);
            sim.players[0].player.pos = a;
            let crossed = sim.flight(eye, dir, &sim.start_rooms(Shooter::Player(0), eye));
            let stop = sim.world.bullet_hit_past_glass(eye, dir, d, &crossed).filter(|h| h.dist < d - 1.0);
            let picture = stop.and_then(|h| h.material).and_then(|m| sim.level.picture(m).map(str::to_string));
            println!("viewer_ray {map}: hidden {a:?} -> {b:?} stop {:?} {picture:?} room {:?}, drawn between {:?}", stop.map(|h| h.dist as i32), stop.and_then(|h| h.room), drawn_between(&sim, eye, chest));
        }
        assert_eq!(unreached_after, 0, "{map}");
    }
}

/// The room his ray starts in is the one he has as he stands now: kneeling down, or stepping aside, counts at once
#[test]
fn the_start_room_follows_a_man_who_kneels_or_steps_aside() {
    let Some(mut sim) = level_with_a_man("data/map/BT02/bt02.map", [0.0; 3]) else { return };
    sim.viewer_ray = true;
    let me = Shooter::Player(0);
    let fresh = |sim: &Sim, eye: V3| {
        sim.start_room_memo.borrow_mut().clear();
        sim.start_rooms(me, eye)
    };
    let (mut knelt, mut moved) = (0, 0);
    for (n, a) in standing_places(&sim).into_iter().enumerate() {
        for k in 0..16 {
            let turn = k as f32 * std::f32::consts::TAU / 16.0;
            let off = [40.0 * turn.cos(), 40.0 * turn.sin()];
            for up in [90.0, 130.0, 170.0] {
                let eye = [a[0] + off[0], a[1] + up, a[2] + off[1]];
                (sim.players[0].player.pos, sim.players[0].player.crouched) = (a, false);
                let standing = fresh(&sim, eye);
                sim.players[0].player.crouched = true;
                let warm = sim.start_rooms(me, eye);
                assert_eq!(warm, fresh(&sim, eye), "place {n} {a:?}, eye {eye:?}");
                knelt += usize::from(standing != warm);
            }
            // Standing there, and asked from here
            let there = [a[0] + 5.0 * off[0], a[1], a[2] + 5.0 * off[1]];
            let (eye, to) = ([there[0], there[1] + 160.0, there[2]], [a[0] + 900.0, a[1] + 117.0, a[2]]);
            // (no one steps to where the level has no floor)
            if sim.sht_floor_room(there).is_none() {
                continue;
            }
            (sim.players[0].player.pos, sim.players[0].player.crouched) = (a, false);
            let (asked, here) = (sim.round_would_reach(0, there, eye, to), sim.own_round_reaches(me, eye, to, &[]));
            sim.players[0].player.pos = there;
            assert_eq!(asked, sim.own_round_reaches(me, eye, to, &[]), "place {n} {a:?} to {there:?}");
            moved += usize::from(asked != here);
        }
    }
    println!("viewer_ray: kneeling changed the start room {knelt} times, stepping aside the answer {moved} times");
    assert!(knelt > 0 && moved > 0, "{knelt} {moved}");
}
