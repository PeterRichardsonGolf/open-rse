use super::*;
use std::collections::HashMap;

fn dist(a: V3, b: V3) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
}

/// How far `p` is from the box of `zone`
fn off(p: V3, zone: &(V3, V3)) -> f32 {
    dist(p, [0, 1, 2].map(|k| p[k].clamp(zone.0[k], zone.1[k])))
}

/// A room of `nx` by `nz` points 100 apart from (x, z), all leading to its link's end at the first
fn room(x: f32, z: f32, nx: usize, nz: usize) -> Vec<Vec<(V3, Vec<u32>)>> {
    vec![(0..nx * nz).map(|i| ([x + (i % nx) as f32 * 100.0, 0.0, z + (i / nx) as f32 * 100.0], vec![0])).collect()]
}

/// Ten closets of 2 by 2 points in a row, and a hall of 30 by 30 beyond them
fn closets_and_hall() -> Sht {
    let names: Vec<String> = (101..112).map(|n| n.to_string()).collect();
    let mut rooms: Vec<(&str, _)> = (0..10).map(|k| (names[k].as_str(), room(k as f32 * 400.0, 0.0, 2, 2))).collect();
    rooms.push((names[10].as_str(), room(0.0, 1000.0, 30, 30)));
    let links: Vec<_> = (0..11).map(|r| ((r, 0, 0), (r, 0, 0))).collect();
    crate::sht::parse(&crate::sht::tests::file(&rooms, &links, 0), 0).unwrap()
}

const OPEN: Place = Place { zones: &[], seen: &|_| false, team_seen: None, alone: false, away_from: &[], clear: 0.0 };

#[test]
fn small_rooms_do_not_take_most_of_a_hunt() {
    let level = closets_and_hall();
    for seed in 1..30u64 {
        let got = spawns(&level, 30, &mut (seed | 1), &OPEN);
        assert_eq!(got.len(), 30, "seed {seed}");
        let hall = got.iter().filter(|s| s.at[2] >= 1000.0).count();
        assert!((15..30).contains(&hall), "seed {seed}: {hall} of 30 in the hall, which holds nearly all the floor");
        for (i, a) in got.iter().enumerate() {
            assert!(got[..i].iter().all(|b| dist(a.at, b.at) >= GAPS[2]), "seed {seed}: two on one spot");
        }
    }
}

/// More than four men within 3 m, the man himself counted
fn bunched(at: &[V3]) -> usize {
    at.iter().filter(|a| at.iter().filter(|b| dist(**a, **b) < CROWD_REACH).count() > CROWD_MEN).count()
}

#[test]
fn nobody_is_bunched_where_the_level_has_room() {
    let hall = crate::sht::parse(&crate::sht::tests::file(&[("101", room(0.0, 0.0, 20, 20))], &[((0, 0, 0), (0, 0, 0))], 0), 0).unwrap();
    for (count, seed) in [45, 65].into_iter().flat_map(|c| (1..30u64).map(move |s| (c, s))) {
        let got = spawns(&hall, count, &mut (seed | 1), &OPEN);
        assert_eq!(got.len(), count, "seed {seed}");
        assert_eq!(bunched(&got.iter().map(|s| s.at).collect::<Vec<_>>()), 0, "{count} asked for, seed {seed}");
    }
}

#[test]
fn every_start_keeps_clear_of_every_insertion_zone_even_through_walls() {
    let level = closets_and_hall();
    let zones = [([0.0; 3], [100.0, 0.0, 100.0]), ([2800.0, 0.0, 3800.0], [2900.0, 0.0, 3900.0])];
    // Asked for more than fit: the zones stay clear and fewer start
    for count in [10, 60, 1000] {
        let got = spawns(&level, count, &mut 7, &Place { zones: &zones, ..OPEN });
        assert!(!got.is_empty());
        let near = got.iter().flat_map(|s| zones.iter().map(|z| off(s.at, z))).fold(f32::MAX, f32::min);
        assert!(near >= ZONE_CLEAR[2], "{count} asked for: one {near} from a zone");
    }
}

#[test]
fn nobody_starts_in_sight_of_a_zone_while_other_points_are_left() {
    let level = closets_and_hall();
    let seen = |p: V3| p[0] < 1500.0;
    let got = spawns(&level, 20, &mut 7, &Place { seen: &seen, ..OPEN });
    assert_eq!(got.len(), 20);
    assert!(got.iter().all(|s| !seen(s.at)));
    // With every point in sight they start all the same
    assert_eq!(spawns(&level, 20, &mut 7, &Place { seen: &|_| true, ..OPEN }).len(), 20);
}

#[test]
fn fire_teams_are_one_to_four_men_together_and_a_lone_wolf_meets_singles_and_pairs() {
    let level = closets_and_hall();
    for alone in [false, true] {
        let mut sizes: HashMap<usize, usize> = HashMap::new();
        for seed in 1..30u64 {
            let got = spawns(&level, 30, &mut (seed | 1), &Place { alone, ..OPEN });
            let mut teams: HashMap<usize, Vec<V3>> = HashMap::new();
            got.iter().for_each(|s| teams.entry(s.team).or_default().push(s.at));
            for men in teams.values() {
                *sizes.entry(men.len()).or_default() += 1;
                assert!(men.iter().all(|m| dist(*m, men[0]) <= TEAM_REACH), "seed {seed}: a team spread out: {men:?}");
            }
        }
        let mut kinds: Vec<usize> = sizes.keys().copied().collect();
        kinds.sort();
        assert_eq!(kinds, if alone { vec![1, 2] } else { vec![1, 2, 3, 4] }, "{sizes:?}");
    }
}

#[test]
fn the_seed_decides_the_starts() {
    let level = closets_and_hall();
    let of = |seed: u64| spawns(&level, 30, &mut { seed }, &OPEN);
    assert_eq!(of(7), of(7));
    assert_ne!(of(7), of(9));
    assert!(spawns(&Sht::default(), 5, &mut 7, &OPEN).is_empty());
}

/// Every hunt map: how many start of those asked for, how many are bunched, and beside it the game's own draw
#[test]
fn every_hunt_map_takes_its_terrorists_spread_out_and_off_the_zones() {
    if !std::path::Path::new("data/mission").is_dir() {
        return eprintln!("skipping: no game data");
    }
    let mut files: Vec<std::path::PathBuf> = crate::gamedata::list("data/mission").into_iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("tht"))).collect();
    files.sort();
    let mut maps = 0;
    for file in files {
        let Some(map) = crate::mission::map_of(&file) else { continue };
        let name = file.file_stem().unwrap().to_string_lossy().to_lowercase();
        let Ok(level) = crate::map::read(&map) else { continue };
        let Ok(sht) = crate::sht::read(&map, level.portals.portals.len()) else { continue };
        maps += 1;
        let zones: Vec<(V3, V3)> = crate::mission::layout(&file).insertions.iter().map(|z| (z.min, z.max)).collect();
        let mut line = format!("{name:8} zones {}", zones.len());
        for count in [10, 30, 60, 99] {
            let got = spawns(&sht, count, &mut 7, &Place { zones: &zones, ..OPEN });
            let at: Vec<V3> = got.iter().map(|s| s.at).collect();
            let near = at.iter().flat_map(|p| zones.iter().map(|z| off(*p, z))).fold(f32::MAX, f32::min);
            let old: Vec<V3> = crate::sim::rules::hunt_starts(&sht, count, &mut 7).iter().map(|s| s.0).collect();
            line += &format!(" | {}/{count} bunched {} (game {}) zone {:.0} m", at.len(), bunched(&at), bunched(&old), near / 100.0);
            assert!(near >= ZONE_CLEAR[2], "{name} {count}: {near}");
            for (i, a) in at.iter().enumerate() {
                assert!(at[..i].iter().all(|b| dist(*a, *b) >= GAPS[2]), "{name} {count}: two on one spot");
            }
        }
        println!("{line}");
    }
    println!("{maps} hunt maps");
    assert!(maps > 0, "no hunt map was read");
}

/// A game of `name` as one played alone starts it at medium from `seed`, `count` terrorists asked for, the fire
/// teams on or off; None without the game's data
fn started(name: &str, seed: u64, count: Option<usize>, teams: bool) -> Option<crate::sim::Sim> {
    let file = crate::mission::named(name, crate::mission::Difficulty::Medium)?;
    let map = crate::mission::map_of(&file)?;
    let setup = crate::net::proto::Setup { map: map.display().to_string(), model: "data/character/team_hrt/blue_M_a.CRP".into(), mission: Some(file.display().to_string()), seed, ..crate::score::rules() };
    let starts = crate::sim::characters::TerroristStarts { hunt_teams: teams, asked: count, ..crate::sim::characters::TerroristStarts::live(crate::mission::Difficulty::Medium, &[]) };
    crate::net::setup::build_sim_placing(&setup, |path, level, world, c| Ok(crate::sim::characters::start_terrorists(path, level, seed, &starts, Vec::new, world, c)?.0)).ok()
}

/// Who stands where, facing which way, with what in his hands and on him
fn placed(sim: &crate::sim::Sim) -> Vec<String> {
    sim.npcs.iter().map(|n| format!("{} {:?} {} {} {:?} {:?} {:?} {:?}", n.name, n.pos, n.floor, n.yaw, n.weapon, n.body, (n.armor, n.gear_load), n.fire_team)).collect()
}

/// The first mission of the data of `kind` that starts
fn mission_of(kind: crate::mission::Kind) -> Option<String> {
    let mut files: Vec<std::path::PathBuf> = crate::gamedata::list("data/mission");
    files.sort();
    files.iter().filter(|p| crate::mission::kind_of(p) == kind).filter_map(|p| Some(p.file_stem()?.to_str()?.to_string())).find(|name| started(name, 7, None, false).is_some_and(|sim| !sim.npcs.is_empty()))
}

#[test]
fn only_the_hunts_start_otherwise_with_the_fire_teams_on() {
    use crate::mission::Kind;
    if !std::path::Path::new("data/mission").is_dir() {
        return eprintln!("skipping: no game data");
    }
    for kind in [Kind::Classic, Kind::Assault, Kind::HostageRescue, Kind::Defend, Kind::Recon] {
        let name = mission_of(kind).unwrap_or_else(|| panic!("no {kind:?} mission in the data"));
        let off = started(&name, 7, None, false).unwrap_or_else(|| panic!("{name} does not start"));
        let on = started(&name, 7, None, true).unwrap();
        assert!(!off.npcs.is_empty(), "{name}");
        assert_eq!(placed(&on), placed(&off), "{kind:?} {name}");
    }
}

/// The insertion zones of the mission `name`
fn zones_of(name: &str) -> Vec<(V3, V3)> {
    let file = crate::mission::named(name, crate::mission::Difficulty::Medium).unwrap();
    crate::mission::layout(&file).insertions.iter().map(|z| (z.min, z.max)).collect()
}

/// The sizes of a game's fire teams; the set teams of the mission are in none
fn teams_of(sim: &crate::sim::Sim) -> HashMap<usize, Vec<V3>> {
    let mut teams: HashMap<usize, Vec<V3>> = HashMap::new();
    sim.npcs.iter().for_each(|n| {
        if let Some(t) = n.fire_team {
            teams.entry(t).or_default().push(n.pos);
        }
    });
    teams
}

#[test]
fn a_hunt_starts_in_fire_teams_off_the_zones_and_a_lone_wolf_in_singles_and_pairs() {
    use crate::mission::Kind;
    if !std::path::Path::new("data/mission").is_dir() {
        return eprintln!("skipping: no game data");
    }
    for (kind, most) in [(Kind::TerroristHunt, 4), (Kind::LoneWolf, 2)] {
        let name = mission_of(kind).unwrap_or_else(|| panic!("no {kind:?} mission in the data"));
        let zones = zones_of(&name);
        let mut largest = 0;
        for seed in 1..6u64 {
            let sim = started(&name, seed, Some(30), true).unwrap();
            let teams = teams_of(&sim);
            let men: usize = teams.values().map(Vec::len).sum();
            assert_eq!(men, 30, "{name} seed {seed}");
            largest = largest.max(teams.values().map(Vec::len).max().unwrap());
            for p in teams.values().flatten() {
                assert!(zones.iter().all(|z| off(*p, z) >= ZONE_CLEAR[2]), "{name} seed {seed}: {p:?} by a zone");
            }
            assert_eq!(placed(&sim), placed(&started(&name, seed, Some(30), true).unwrap()), "{name} seed {seed}");
        }
        assert_eq!(largest, most, "{name}");
    }
}

#[test]
fn with_the_fire_teams_off_a_hunt_takes_the_games_own_draw_start_for_start() {
    use crate::mission::Kind;
    if !std::path::Path::new("data/mission").is_dir() {
        return eprintln!("skipping: no game data");
    }
    let name = mission_of(Kind::TerroristHunt).unwrap();
    let file = crate::mission::named(&name, crate::mission::Difficulty::Medium).unwrap();
    let sim = started(&name, 7, Some(30), false).unwrap();
    // The game's own draw, as a hunt was started before there were fire teams
    let live = crate::sim::characters::TerroristStarts::live(crate::mission::Difficulty::Medium, &[]);
    let mut teams = crate::mission::read(&file).unwrap();
    let (zones, flags) = (crate::mission::layout(&file).insertions, crate::mission::room_flags(&file));
    crate::mission::place_hunt_with(&mut teams, 30, sim.level.as_ref(), 7, &live.hunt, &[], live.spacing, &zones, Some((&zones, &flags))).unwrap();
    let drawn: Vec<(&String, V3)> = teams.iter().filter(|t| t.at_node).map(|t| (&t.members[0].name, t.starts[0].0)).collect();
    assert_eq!(drawn.len(), 30, "{name}");
    for (man, at) in drawn {
        let npc = sim.npcs.iter().find(|n| n.name == *man).unwrap_or_else(|| panic!("{name}: no {man}"));
        // Stood at his start: the floor and his own room for his body move him no further than a step
        assert!((npc.pos[0] - at[0]).abs() < 50.0 && (npc.pos[2] - at[2]).abs() < 50.0, "{name} {man}: {:?}, drawn {at:?}", npc.pos);
    }
    assert!(sim.npcs.iter().all(|n| n.fire_team.is_none()));
}

/// A safe distance keeps the fire teams from the team's start too, and more than the game's 30 start
#[test]
fn the_safe_distance_and_the_uncapped_count_hold_for_fire_teams() {
    let level = closets_and_hall();
    let from = [[0.0f32, 0.0, 0.0]];
    let got = spawns(&level, 60, &mut 7, &Place { away_from: &from, clear: 1500.0, ..OPEN });
    assert_eq!(got.len(), 60);
    assert!(got.iter().all(|s| dist(s.at, from[0]) >= 1500.0));
}



/// One room of `nx` by `nz` points `step` apart from the origin, far enough apart that every point takes a man
fn yard(nx: usize, nz: usize, step: f32) -> Sht {
    let points = (0..nx * nz).map(|i| ([(i % nx) as f32 * step, 0.0, (i / nx) as f32 * step], vec![0])).collect();
    crate::sht::parse(&crate::sht::tests::file(&[("101", vec![points])], &[((0, 0, 0), (0, 0, 0))], 0), 0).unwrap()
}

/// A zone west of the yard: a point's distance to it is its x
const WEST: [(V3, V3); 1] = [([-400.0, 0.0, 0.0], [0.0, 0.0, 4000.0])];

/// With no team places the starts are those of before recording version 182, start for start
#[test]
fn without_the_team_places_the_starts_are_as_they_were() {
    let level = closets_and_hall();
    let zones = [([0.0; 3], [100.0, 0.0, 100.0])];
    for (count, alone, seed, was) in [(30, false, 7u64, 9888777.0), (60, true, 9, 38268888.0), (200, false, 11, 339712824.0)] {
        let got = spawns(&level, count, &mut { seed }, &Place { zones: &zones, seen: &|p| p[0] < 1500.0, alone, ..OPEN });
        let sum: f64 = got.iter().enumerate().map(|(i, s)| (i + 1) as f64 * (s.at[0] + 7.0 * s.at[2] + s.heading + 3.0 * s.team as f32) as f64).sum();
        assert_eq!((got.len(), sum), (count, was));
    }
}

/// Columns 800 to 1200 apart: 10 of them on 13 are far enough for 10, 20 or 30 m
#[test]
fn no_distance_is_given_up_while_the_men_have_room() {
    // 50 points at 30 m or more: fewer than four for each of 30 men, and room for all of them
    let level = yard(13, 10, 400.0);
    for seed in 1..10u64 {
        let got = spawns(&level, 30, &mut (seed | 1), &Place { zones: &WEST, team_seen: Some(&|_| false), ..OPEN });
        assert_eq!(got.len(), 30);
        assert!(got.iter().all(|s| s.at[0] >= ZONE_CLEAR[0] && s.clear == ZONE_CLEAR[0] && !s.in_sight), "seed {seed}");
    }
}

#[test]
fn a_distance_is_given_up_only_for_the_men_who_do_not_fit() {
    let level = yard(13, 10, 400.0);
    for seed in 1..10u64 {
        let got = spawns(&level, 70, &mut (seed | 1), &Place { zones: &WEST, team_seen: Some(&|_| false), ..OPEN });
        assert_eq!(got.len(), 70);
        assert_eq!(got.iter().filter(|s| s.at[0] >= ZONE_CLEAR[0]).count(), 50, "seed {seed}: every point at 30 m or more is taken");
        assert!(got.iter().all(|s| s.at[0] >= ZONE_CLEAR[1]), "seed {seed}");
    }
}

#[test]
fn hidden_points_come_first_and_the_rest_start_seen_at_the_far_end() {
    let level = yard(13, 10, 400.0);
    // Columns at 4000, 4400 and 4800 are in the zone's sight; 70 points at 10 m or more are hidden
    let seen = |p: V3| p[0] >= 4000.0;
    for seed in 1..10u64 {
        let place = Place { zones: &WEST, seen: &seen, team_seen: Some(&|_| false), ..OPEN };
        let got = spawns(&level, 70, &mut (seed | 1), &place);
        assert_eq!((got.len(), got.iter().filter(|s| s.in_sight).count()), (70, 0), "seed {seed}");
        let got = spawns(&level, 90, &mut (seed | 1), &place);
        assert_eq!(got.len(), 90);
        let shown: Vec<V3> = got.iter().filter(|s| s.in_sight).map(|s| s.at).collect();
        assert_eq!(shown.len(), 20, "seed {seed}");
        assert!(shown.iter().all(|p| p[0] >= 4400.0), "seed {seed}: seen men nearer than the far end: {shown:?}");
    }
}

#[test]
fn points_in_sight_of_the_team_are_hidden_from_nobody_and_taken_last() {
    let level = yard(13, 10, 400.0);
    // The zone's own samples see the first rows, a place the team starts at sees the last
    let seen = |p: V3| p[2] < 800.0;
    let team_seen = |p: V3| p[2] >= 2800.0;
    let place = Place { zones: &WEST, seen: &seen, team_seen: Some(&team_seen), ..OPEN };
    // 10 columns at 10 m or more by 5 rows are hidden
    for seed in 1..10u64 {
        let got = spawns(&level, 50, &mut (seed | 1), &place);
        assert_eq!((got.len(), got.iter().filter(|s| s.in_sight).count()), (50, 0), "seed {seed}");
        assert!(got.iter().all(|s| !seen(s.at) && !team_seen(s.at)));
        let got = spawns(&level, 60, &mut (seed | 1), &place);
        assert_eq!((got.len(), got.iter().filter(|s| s.in_sight).count()), (60, 10), "seed {seed}");
        assert!(got.iter().all(|s| !team_seen(s.at)), "seed {seed}: used places' sight before the others'");
    }
}

#[test]
fn every_zone_stays_off_limits_and_all_still_start_when_everything_is_seen() {
    let level = yard(13, 10, 400.0);
    let got = spawns(&level, 1000, &mut 7, &Place { zones: &WEST, seen: &|_| true, team_seen: Some(&|_| true), ..OPEN });
    assert_eq!(got.len(), 100);
    assert!(got.iter().all(|s| s.at[0] >= ZONE_CLEAR[2] && s.in_sight));
}

#[test]
fn hidden_first_keeps_the_team_sizes() {
    let level = closets_and_hall();
    for alone in [false, true] {
        let mut kinds = std::collections::BTreeSet::new();
        for seed in 1..30u64 {
            let got = spawns(&level, 30, &mut (seed | 1), &Place { alone, team_seen: Some(&|p| p[0] < 1500.0), ..OPEN });
            assert_eq!(got.len(), 30);
            let mut teams: HashMap<usize, usize> = HashMap::new();
            got.iter().for_each(|s| *teams.entry(s.team).or_default() += 1);
            kinds.extend(teams.values().copied());
        }
        assert_eq!(kinds.into_iter().collect::<Vec<_>>(), if alone { vec![1, 2] } else { vec![1, 2, 3, 4] });
    }
}

/// The owner's round: citystreet's hunt, 50 terrorists, the team at the plan's places
#[test]
fn a_hunt_starts_nobody_in_sight_of_where_the_team_starts() {
    let Some(file) = crate::mission::named("MP_RS04_THT", crate::mission::Difficulty::Medium) else { return eprintln!("skipping: no game data") };
    let map = crate::mission::map_of(&file).unwrap();
    let setup = crate::net::proto::Setup { map: map.display().to_string(), model: "data/character/team_hrt/blue_M_a.CRP".into(), mission: Some(file.display().to_string()), seed: 7, ..crate::score::rules() };
    let plan = crate::mission::insertion_of(&file, crate::plan::StartRule::live(7)).expect("a plan");
    for seed in 1..6u64 {
        let starts = crate::sim::characters::TerroristStarts { hunt_teams: true, hunt_hidden: true, asked: Some(30), ..crate::sim::characters::TerroristStarts::live(crate::mission::Difficulty::Medium, &[]) };
        let mut places = Vec::new();
        let sim = crate::net::setup::build_sim_placing(&setup, |path, level, world, c| {
            let room = |p| crate::sim::room_with_floor(level, world, p);
            places = plan.spots(room).into_iter().chain(plan.teams.iter().flat_map(|t| t.spots(room))).collect();
            Ok(crate::sim::characters::start_terrorists(path, level, seed, &starts, || places.clone(), world, c)?.0)
        }).unwrap();
        let (zones, team) = (seen_from(&sim.world, &zones_of("MP_RS04_THT")), seen_from_places(&sim.world, &places));
        let men: Vec<&crate::sim::characters::Npc> = sim.npcs.iter().filter(|n| n.fire_team.is_some()).collect();
        assert_eq!(men.len(), 30);
        for n in men {
            assert_eq!(n.start_sight.map(|s| s.0), Some(false), "seed {seed}: {}", n.name);
            let feet = [n.pos[0], n.floor, n.pos[2]];
            assert!(!team(feet) && !zones(feet), "seed {seed}: {} at {feet:?} is seen", n.name);
        }
    }
}
