//! A later game's level splits its outdoors into several rooms that overlap widely: a man's room cannot be told there

use super::*;

const MAP: &str = "Mods/Origmiss/Map/M15_Red_Square/m15_red_square.map";

fn red_square() -> Option<std::rc::Rc<dyn crate::level::Level>> {
    later("RR_LATER_GAME", MAP)
}

/// Where the player stood at two of the marks, and the way along the street out of which he walked through the fronts
const WALKS: [(V3, [f32; 2]); 4] = [
    ([-1500.6, -180.0, 109.3], [-1.0, 0.0]),
    ([-1500.6, -180.0, 109.3], [1.0, 0.0]),
    ([-4529.3, 0.0, -4893.8], [-1.0, 0.0]),
    ([-4529.3, 0.0, -4893.8], [1.0, 0.0]),
];

fn sim_on(level: &std::rc::Rc<dyn crate::level::Level>, culling: bool) -> Sim {
    let world = CollisionWorld::from_level(level.as_ref(), crate::collision::Params::default());
    let config = Config { magazine: 30, ammo: 30, reserve: 90, grenades: 3, speed_scale: 1.0, seed: 7, culling };
    let mut sim = Sim::new(level.clone(), world, config, None, Vec::new());
    sim.god = true;
    sim
}

fn player_walks(sim: &mut Sim, way: [f32; 2]) -> V3 {
    let mut input = Input { forward: true, run: true, ..Input::default() };
    input.set_look(crate::net::bot::yaw_of([way[0], 0.0, way[1]]), 0.0);
    for _ in 0..360 {
        sim.tick(&[input], TICK);
    }
    sim.players[0].player.pos
}

#[test]
fn the_street_fronts_stop_the_player() {
    let Some(level) = red_square() else { return };
    let mut through = Vec::new();
    for (from, way) in WALKS {
        let ends: Vec<V3> = [true, false].map(|culling| {
            let mut sim = sim_on(&level, culling);
            sim.add_player(from);
            player_walks(&mut sim, way)
        }).to_vec();
        // As where every face of the level is solid, and never down through the ground
        if dist3(ends[0], ends[1]) > 1.0 || ends[0][1] < from[1] - 200.0 {
            through.push((from, way, ends));
        }
    }
    assert!(through.is_empty(), "{through:?}");
}

#[test]
fn the_street_fronts_stop_an_ai_man() {
    let Some(level) = red_square() else { return };
    let mut through = Vec::new();
    for (from, way) in WALKS {
        let ends: Vec<V3> = [true, false].map(|culling| {
            let mut sim = sim_on(&level, culling);
            let mut npc = Npc { pos: from, floor: from[1], ..Npc::default() };
            for _ in 0..360 {
                let d = [way[0] * 300.0 * TICK, way[1] * 300.0 * TICK];
                let (to, floor) = Sim::walk_in_own_rooms(&mut sim.world, &mut sim.applied_rooms, &sim.visibility, &sim.level, sim.sht.as_ref(), sim.culling, true, sim.link_floor, &mut npc, d, TICK);
                npc.pos = to;
                npc.floor = floor.unwrap_or(npc.floor);
            }
            npc.pos
        }).to_vec();
        if dist3(ends[0], ends[1]) > 1.0 || ends[0][1] < from[1] - 200.0 {
            through.push((from, way, ends));
        }
    }
    assert!(through.is_empty(), "{through:?}");
}

#[test]
fn every_room_of_a_later_level_is_drawn_and_solid_whatever_is_asked() {
    let Some(level) = red_square() else { return };
    let mut sim = sim_on(&level, true);
    assert!(!sim.culling, "every room drawn, room 1000 with the rest");
    sim.add_player(WALKS[0].0);
    sim.tick(&[Input { toggle_culling: true, ..Input::default() }], TICK);
    assert!(!sim.culling, "the key leaves it so");
    // A bullet or a line of sight asked for one room's faces meets every room's
    let eye = [-1500.6, -30.0, 109.3];
    let dir = [-1.0, 0.0, 0.0];
    let all = sim.world.bullet_hit(eye, dir, 20000.0).expect("a front across the street").dist;
    sim.world.set_solid_rooms(Some(&[crate::collision::SolidRoom::whole(10)]));
    for hit in [sim.world.bullet_hit(eye, dir, 20000.0), sim.world.bullet_hit_in(eye, dir, 20000.0, &[10]), sim.world.sight_hit_in(eye, dir, 20000.0, &[10])] {
        assert_eq!(hit.map(|h| h.dist), Some(all));
    }
    // Sight needs no chain of doorways between two men's rooms
    assert!(sim.visibility.rooms_along(&[10], &[113], eye, [0.0, 0.0, 0.0], &[]).is_some());
}

fn later(env: &str, map: &str) -> Option<std::rc::Rc<dyn crate::level::Level>> {
    let Some(install) = std::env::var_os(env).map(std::path::PathBuf::from).filter(|d| d.join(map).is_file()) else {
        eprintln!("SKIPPED: no {map} in an install named by {env}");
        return None;
    };
    Some(std::rc::Rc::new(crate::rse::level::LaterLevel::open(&install, std::path::Path::new(map)).unwrap()))
}

#[test]
#[ignore = "timing"]
fn tick_time_on_the_largest_maps() {
    for (env, map) in [
        ("RR_LATER_GAME", "Mods/Mp2/Map/C02_Military_Camp/c02_military_camp.map"),
        ("RR_LATER_GAME", "Mods/Mp2/Map/C06_Polling_Center/c06_polling_center.map"),
        ("RR_LATER_GAME2", "Mods/Origmiss/Map/M01_TVStation/m01_tvstation.map"),
        ("RR_LATER_GAME", "Mods/Origmiss/Map/m13_Airbase/m13_airbase.map"),
        ("RR_LATER_GAME", "Mods/Origmiss/Map/m12_docks/m12_docks.map"),
        ("RR_LATER_GAME", MAP),
    ] {
        let Some(level) = later(env, map) else { continue };
        let mut sim = sim_on(&level, true);
        // Forty men about the first floor faces found, each walking a circle
        let mut spots = Vec::new();
        for f in level.faces().iter().filter(|f| f.normal[1] > 0.99).step_by(97) {
            let c = [0, 1, 2].map(|k| (f.corners[0][k] + f.corners[1][k] + f.corners[2][k]) / 3.0);
            if spots.len() < 40 && sim.world.ground_at(c[0], c[2], c[1] + 20.0).is_some() {
                spots.push(c);
            }
        }
        sim.add_player(spots[0]);
        let mut men: Vec<Npc> = spots.iter().map(|&p| Npc { pos: p, floor: p[1], ..Npc::default() }).collect();
        let start = std::time::Instant::now();
        for t in 0..600u32 {
            let mut input = Input { forward: true, ..Input::default() };
            input.set_look(t as f32, 0.0);
            sim.tick(&[input], TICK);
            for (i, npc) in men.iter_mut().enumerate() {
                let a = (t as f32 * 0.02) + i as f32;
                let d = [a.sin() * 300.0 * TICK, a.cos() * 300.0 * TICK];
                let (to, floor) = Sim::walk_in_own_rooms(&mut sim.world, &mut sim.applied_rooms, &sim.visibility, &sim.level, sim.sht.as_ref(), sim.culling, true, sim.link_floor, npc, d, TICK);
                npc.pos = to;
                npc.floor = floor.unwrap_or(npc.floor);
            }
        }
        eprintln!("EXP tick {:.3} ms, {} men, {}", start.elapsed().as_secs_f64() * 1000.0 / 600.0, men.len(), map);
    }
}

#[test]
#[ignore = "timing"]
fn tick_time_of_castles_doors_among_a_hundred_and_twenty_men() {
    let Some(level) = later("RR_LATER_GAME", "Mods/Origmiss/Map/MP06_Castle/mp_castle.map") else { return };
    let mut sim = sim_on(&level, true);
    (sim.double_doors, sim.door_sounds, sim.animated_doors) = (true, true, true);
    let at = sim.doors[0].center(0.0);
    sim.add_player([at[0], at[1], at[2] + 4000.0]);
    // Spread over the grounds, clear of the doors
    sim.npcs = (0..120).map(|i| {
        let p = [at[0] + 2000.0 + (i % 12) as f32 * 80.0, at[1], at[2] + (i / 12) as f32 * 80.0];
        Npc { pos: p, floor: p[1], ..Npc::default() }
    }).collect();
    let start = std::time::Instant::now();
    for t in 0..1800u32 {
        if t % 90 == 0 {
            for s in &mut sim.door_states {
                s.head(t % 180 == 0);
            }
        }
        sim.tick(&[Input::default()], TICK);
    }
    eprintln!("EXP castle 120 men, {} doors swinging: tick {:.3} ms", sim.doors.len(), start.elapsed().as_secs_f64() * 1000.0 / 1800.0);
}

// Stock maps where two rooms as large as open ground lie over much the same ground
#[test]
#[ignore = "a count over the installs"]
fn the_stock_maps_with_overlapping_outdoor_rooms_are_counted() {
    // In engine units, centimetres: a side of ground no inner room has
    const LARGE: f32 = 3000.0;
    let maps = crate::rse::map4::tests::later_files("map");
    let (mut read, mut overlapping) = (0, 0);
    for map in &maps {
        let install = map.ancestors().find(|a| a.join("Mods").is_dir()).expect("in an install");
        let Ok(level) = crate::rse::level::LaterLevel::open(install, map.strip_prefix(install).unwrap()) else { continue };
        read += 1;
        let level: std::rc::Rc<dyn crate::level::Level> = std::rc::Rc::new(level);
        let bounds: Vec<[f32; 6]> = level.rooms().rooms.iter().filter_map(|r| {
            r.sherman_levels.iter().flat_map(|l| &l.tm_with_aabb).map(|v| v.bounds())
                .reduce(|a, b| std::array::from_fn(|k| if k < 3 { a[k].min(b[k]) } else { a[k].max(b[k]) }))
        }).collect();
        let large: Vec<&[f32; 6]> = bounds.iter().filter(|b| b[3] - b[0] >= LARGE && b[5] - b[2] >= LARGE).collect();
        let pairs = large.iter().enumerate().flat_map(|(i, a)| large[i + 1..].iter().map(move |b| (a, b)))
            .filter(|(a, b)| a[3].min(b[3]) - a[0].max(b[0]) >= LARGE && a[5].min(b[5]) - a[2].max(b[2]) >= LARGE && a[1] < b[4] && b[1] < a[4])
            .count();
        overlapping += usize::from(pairs > 0);
        eprintln!("EXP rooms {} large {} overlapping pairs {pairs}", map.file_stem().unwrap().to_string_lossy(), large.len());
    }
    eprintln!("EXP maps {read}, with overlapping outdoor rooms {overlapping}");
}

/// Two places on Red Square, `far` apart at most, that sound's rooms put in different ones with no way of doorways
/// between them within 1000: in the open, or with a wall between (`walled`)
fn apart(sim: &Sim, walled: bool) -> (V3, V3) {
    let graph = crate::propagation::Graph::of_map(&sim.level);
    let floor = |x: f32, z: f32| sim.world.ground_at(x, z, -100.0).filter(|y| (y + 180.0).abs() < 5.0).map(|y| [x, y, z]);
    let head = |p: V3| [p[0], p[1] + 150.0, p[2]];
    for i in 0..120 {
        for j in 0..120 {
            let Some(a) = floor(-7500.0 + i as f32 * 100.0, -5000.0 + j as f32 * 100.0) else { continue };
            let Some(ra) = sim.sound_room(a) else { continue };
            for d in [200.0, -200.0, 300.0, -300.0, 400.0, -400.0].into_iter().flat_map(|d| [[d, 0.0], [0.0, d]]) {
                let Some(b) = floor(a[0] + d[0], a[2] + d[1]) else { continue };
                let Some(rb) = sim.sound_room(b).filter(|&r| r != ra) else { continue };
                // A wall stops a line between them at every height a man has, the open stops none
                let shut = |y: f32| {
                    let (from, to) = (up(a, y), up(b, y));
                    let len = dist3(from, to);
                    let way = [(to[0] - from[0]) / len, 0.0, (to[2] - from[2]) / len];
                    sim.world.bullet_hit(from, way, len).is_some() || sim.world.bullet_hit(to, [-way[0], 0.0, -way[2]], len).is_some()
                };
                let hits = [20.0, 60.0, 100.0, 150.0, 200.0].into_iter().filter(|&y| shut(y)).count();
                let sources = crate::propagation::spread(&graph, head(a), ra, 300.0, 1000.0, 1.0, &|_| false);
                if hits == if walled { 5 } else { 0 } && crate::propagation::heard_through(&sources, head(b), rb).is_none() {
                    return (a, b);
                }
            }
        }
    }
    panic!("no such pair, walled {walled}");
}

fn up(p: V3, y: f32) -> V3 {
    [p[0], p[1] + y, p[2]]
}

#[test]
fn an_ai_man_on_red_square_hears_a_shot_in_the_open_whatever_rooms_say_and_not_through_a_wall() {
    let Some(level) = red_square() else { return };
    for walled in [false, true] {
        let mut sim = sim_on(&level, true);
        sim.original_hearing = true;
        let (a, b) = apart(&sim, walled);
        let mind = crate::sim::terrorist::Mind::new(crate::mission::Alertness::Bored, 0.4, 0.3, 4000.0, crate::sim::aim::MP5K, 30, 3);
        sim.npcs.push(Npc { pos: b, floor: b[1], mind: Some(mind), ..Npc::default() });
        sim.emit(up(a, 150.0), hearing::Kind::Gunfire.bit(), hearing::Side::Operative, (300.0, 1000.0), None);
        sim.terrorists(TICK, &[], &mut Vec::new());
        let heard = sim.npcs[0].mind.as_ref().unwrap().heard_kinds & hearing::Kind::Gunfire.bit() != 0;
        assert_eq!(heard, !walled, "walled {walled}: {a:?} to {b:?}");
    }
}

#[test]
fn the_player_on_red_square_hears_a_shot_in_the_open_whatever_rooms_say() {
    let Some(level) = red_square() else { return };
    let sim = sim_on(&level, true);
    let ways = crate::soundway::Level::new(&sim.level, Default::default());
    let surfaces = crate::stp::Surfaces::default();
    for walled in [false, true] {
        let (a, b) = apart(&sim, walled);
        let ear = up(b, 150.0);
        let room = sim.level.rooms().locate(up(b, 50.0), None);
        let heard = crate::soundway::way(&sim, &ways, &surfaces, ear, room, up(a, 150.0), 300.0, 1000.0, None);
        assert_eq!(heard == crate::occlusion::Render::NEUTRAL, !walled, "walled {walled}: {heard:?}, {a:?} to {b:?}");
    }
}

#[test]
fn a_frag_on_red_square_hurts_a_man_in_the_open_whatever_rooms_say_and_not_through_a_wall() {
    let Some(level) = red_square() else { return };
    for walled in [false, true] {
        let mut sim = sim_on(&level, true);
        (sim.blast_rules, sim.god) = (true, false);
        let (a, b) = apart(&sim, walled);
        sim.add_player(b);
        let (by, hp) = (sim.occupant(0), sim.players[0].hp);
        sim.blast(up(a, 20.0), by, None, "Grenade", None, None, &mut Vec::new());
        assert_eq!(sim.players[0].hp < hp, !walled, "walled {walled}: {a:?} to {b:?}, hp {}", sim.players[0].hp);
    }
}

#[test]
fn a_flash_on_red_square_takes_a_man_in_the_open_whatever_rooms_say_and_not_through_a_wall() {
    let Some(level) = red_square() else { return };
    for walled in [false, true] {
        let mut sim = sim_on(&level, true);
        (sim.blast_rules, sim.original_flash) = (true, true);
        let (a, b) = apart(&sim, walled);
        sim.add_player(b);
        let by = sim.occupant(0);
        let def = Some(std::rc::Rc::new(crate::equipment::GrenadeDef::flashbang()));
        let at = up(a, 100.0);
        sim.thrown.push(Thrown { grenade: Grenade { pos: at, vel: [0.0; 3], fuse: 0.0, spin: 0.0, at_rest: true }, owner: 0, by, side: None, def, room: None, flying: Default::default() });
        let mut face = Input::default();
        face.set_look(crate::net::bot::yaw_of([a[0] - b[0], 0.0, a[2] - b[2]]), 0.0);
        let events = sim.tick(&[face], TICK);
        let felt = events.iter().any(|e| matches!(e, Event::PlayerFlash { whiteout, .. } if *whiteout > 0.0));
        assert_eq!(felt, !walled, "walled {walled}: {a:?} to {b:?}");
    }
}

#[test]
fn a_leaf_of_a_later_level_is_held_by_a_man_whatever_rooms_say() {
    let Some(level) = later("RR_LATER_GAME", "Mods/Origmiss/Map/MP06_Castle/mp_castle.map") else { return };
    let mut sim = sim_on(&level, true);
    let at = sim.doors[0].center(0.0);
    assert!(sim.world.leaf_touches_cylinder(0, 0.0, at_feet(&sim, at), crate::door::ACTOR_RADIUS, crate::door::ACTOR_HEIGHT));
    // A list that names none of the man's rooms
    sim.doors[0].rooms = vec![u32::MAX - 1];
    assert!(sim.leaf_touches(0, 0.0, at_feet(&sim, at)));
}

#[test]
fn men_on_red_square_meet_whatever_rooms_say() {
    let Some(level) = red_square() else { return };
    let mut sim = sim_on(&level, true);
    let (a, b) = apart(&sim, false);
    sim.add_player(a);
    sim.npcs.push(Npc { pos: b, floor: b[1], ..Npc::default() });
    // Read into two rooms no portal joins
    sim.people_links.clear();
    sim.people_rooms = vec![vec![u32::MAX - 1], vec![u32::MAX - 2]];
    let met = sim.people_others(crate::sim::people::Who::Player(0), &[u32::MAX - 1]);
    assert_eq!(met.len(), 1, "{a:?} {b:?}");
}

/// The floor under `at`
fn at_feet(sim: &Sim, at: V3) -> V3 {
    [at[0], sim.world.ground_at(at[0], at[2], at[1]).unwrap_or(at[1]), at[2]]
}
