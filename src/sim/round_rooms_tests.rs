//! A round is stopped by the faces of the rooms it flies through by their doorways, and by no others, and a man's look
//! goes by it (`Sim::round_rooms`).

use std::path::Path;

use super::*;
use crate::collision::Params;
use crate::mission::Stance;

/// The man at the washing room's side on rm02 kneels in the room past the shooter's doorways, in the volume of the
/// ship's outside (605) too, whose face the line crosses without ever flying into it
const EYE: V3 = [28182.0, 33217.0, 30940.0];
const FEET: V3 = [28182.0, 33067.0, 30940.0];
const MAN: V3 = [28646.0, 33127.0, 31171.0];

fn rm02(round_rooms: bool) -> Option<Sim> {
    let (map, model) = ("data/map/rm02/rm02.map", "data/character/team_hrt/blue_M_a.CRP");
    if !Path::new(map).exists() || !Path::new(model).exists() {
        assert!(std::env::var_os("RR_DATA").is_none(), "RR_DATA is set and {map} or {model} is missing");
        println!("skipped: no {map}");
        return None;
    }
    let setup = crate::net::proto::Setup { map: map.to_string(), model: model.to_string(), mission: None, respawn: false, ..crate::net::lab::demo_setup() };
    let mut sim = crate::net::setup::build_sim(&setup).expect("the level builds");
    sim.load_ladder_walls();
    sim.round_rooms = round_rooms;
    assert_eq!(sim.add_player(FEET), Some(0));
    let mut man = crate::sim::squad::tests::terrorist_at(MAN);
    man.stance = Some(Stance::Kneel);
    sim.add_npc(man);
    Some(sim)
}

/// The man's chest, and his rooms
fn man_of(sim: &Sim) -> (V3, Vec<u32>) {
    let (chest, feet) = sim.chest_of(Actor::Npc(0)).expect("the man");
    (chest, sim.line_rooms(feet, None))
}

fn shoots(sim: &mut Sim, by: Shooter, at: V3) -> bool {
    let mut ev = Vec::new();
    sim.bullet_on(EYE, unit3([at[0] - EYE[0], at[1] - EYE[1], at[2] - EYE[2]]), by, &mut ev, None);
    ev.iter().any(|e| matches!(e, Event::BodyHit { npc: 0, .. }))
}

#[test]
fn the_players_round_reaches_the_man_past_the_face_of_a_room_it_never_entered() {
    for (rule, hit) in [(false, false), (true, true)] {
        let Some(mut sim) = rm02(rule) else { return };
        let (chest, theirs) = man_of(&sim);
        assert_eq!(theirs, vec![201, 605]);
        assert_eq!(sim.own_round_reaches(Shooter::Player(0), EYE, chest, &theirs), hit, "rule {rule}");
        assert_eq!(shoots(&mut sim, Shooter::Player(0), chest), hit, "rule {rule}");
    }
}

#[test]
fn another_mans_round_from_the_same_place_reaches_him_too() {
    for (rule, hit) in [(false, false), (true, true)] {
        let Some(mut sim) = rm02(rule) else { return };
        let mut shooter = crate::sim::squad::tests::terrorist_at(FEET);
        shooter.mind = None;
        sim.add_npc(shooter);
        // The player's man is out of the way of the shot
        sim.players[0].player.pos = [28907.0, 32857.0, 31983.666];
        let (chest, theirs) = man_of(&sim);
        assert_eq!(sim.own_round_reaches(Shooter::Character(1), EYE, chest, &theirs), hit, "rule {rule}");
        assert_eq!(shoots(&mut sim, Shooter::Character(1), chest), hit, "rule {rule}");
    }
}

#[test]
fn whom_the_round_reaches_the_shooter_sees() {
    for (rule, seen) in [(false, false), (true, true)] {
        let Some(sim) = rm02(rule) else { return };
        let (chest, theirs) = man_of(&sim);
        let mine = sim.line_rooms(FEET, None);
        for by in [Shooter::Player(0), Shooter::Character(0)] {
            assert_eq!(sim.sees_by(by, EYE, &mine, chest, &theirs), seen, "sees, rule {rule} {by:?}");
            assert_eq!(sim.sight_by(by, EYE, &mine, chest, &theirs), seen, "sight, rule {rule} {by:?}");
        }
        assert_eq!(sim.man_in_sight(0, EYE, chest, Some(Actor::Npc(0)), 30.0), seen, "the squad's look, rule {rule}");
    }
}

/// The shut door of the washing room, about 650 along the line, still stops the round and the look, and a man in no room
/// it flew into is not reached
#[test]
fn a_shut_door_past_him_still_stops_the_round_and_a_room_never_entered_is_not_reached() {
    let Some(sim) = rm02(true) else { return };
    let (chest, theirs) = man_of(&sim);
    let dir = unit3([chest[0] - EYE[0], chest[1] - EYE[1], chest[2] - EYE[2]]);
    let past = [EYE[0] + dir[0] * 800.0, EYE[1] + dir[1] * 800.0, EYE[2] + dir[2] * 800.0];
    let by = Shooter::Player(0);
    assert!(!sim.own_round_reaches(by, EYE, past, &[]));
    assert!(!sim.sees_by(by, EYE, &sim.line_rooms(FEET, None), past, &theirs));
    assert!(!sim.own_round_reaches(by, EYE, chest, &[605]));
}

/// Over every level, pairs of places people stand: how many lines of a man's round, and of his look, `round_rooms` newly
/// lets through and newly stops. `cargo test --release --lib -- --ignored round_rooms_audit --nocapture`
#[test]
#[ignore]
fn round_rooms_audit() {
    let mut maps = Vec::new();
    let mut stack = vec![std::path::PathBuf::from("data/map")];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("map")) {
                if let Ok(real) = std::fs::canonicalize(&p) {
                    if !maps.contains(&real) {
                        maps.push(real);
                    }
                }
            }
        }
    }
    maps.sort();
    // For the round and the look: newly clear, newly stopped
    let (mut totals, mut all, mut levels) = ([[0usize; 2]; 2], 0, 0);
    for path in &maps {
        let Ok(level) = crate::map::read(path) else { continue };
        let level = Rc::new(level);
        let world = CollisionWorld::from_map(&level, Params::default());
        let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling: true };
        let mut sim = Sim::new(level, world, config, None, Vec::new());
        sim.load_ladder_walls();
        (sim.portal_lines, sim.shot_one_room, sim.viewer_ray, sim.bullet_sight) = (true, true, true, true);
        let spots = super::tests::standing_places(&sim);
        if spots.len() < 2 || sim.sht.is_none() {
            continue;
        }
        sim.add_player(spots[0]);
        levels += 1;
        let mut rng: u64 = 0x9e3779b97f4a7c15 ^ spots.len() as u64;
        let mut next = |n: usize| (next_rng(&mut rng) >> 33) as usize % n;
        let (mut counts, mut pairs) = ([[0usize; 2]; 2], 0);
        for _ in 0..600 {
            let (a, b) = (spots[next(spots.len())], spots[next(spots.len())]);
            let (eye, chest) = ([a[0], a[1] + 160.0, a[2]], [b[0], b[1] + 117.0, b[2]]);
            if !(100.0..3000.0).contains(&dist3(eye, chest)) {
                continue;
            }
            pairs += 1;
            sim.players[0].player.pos = a;
            let (mine, theirs) = (sim.line_rooms(a, None), sim.line_rooms(b, None));
            let by = Shooter::Player(0);
            let ways: [bool; 2] = [false, true];
            let got = ways.map(|rule| {
                sim.round_rooms = rule;
                [sim.own_round_reaches(by, eye, chest, &theirs), sim.sees_by(by, eye, &mine, chest, &theirs)]
            });
            for k in 0..2 {
                counts[k][0] += (!got[0][k] && got[1][k]) as usize;
                counts[k][1] += (got[0][k] && !got[1][k]) as usize;
            }
        }
        eprintln!("{}: {pairs} pairs; newly clear, newly stopped: round {:?}, look {:?}", path.display(), counts[0], counts[1]);
        all += pairs;
        for k in 0..2 {
            totals[k][0] += counts[k][0];
            totals[k][1] += counts[k][1];
        }
    }
    eprintln!("total over {levels} levels: {all} pairs; newly clear, newly stopped: round {:?}, look {:?}", totals[0], totals[1]);
}
