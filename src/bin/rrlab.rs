//! The network lab (see `net::lab`): bots fight over pretend connections, in a moment, and the
//! tables say how fair and smooth it was.
//!
//!   rrlab                  every table, 30 seconds of play for each row
//!   rrlab --seconds 120    longer games, steadier figures
//!   rrlab --tune           try settings against one another (see `Tuning`)
//!   rrlab --tactical MAP   the level's mesh, probed links, room records and paths, and its cover map
//!   rrlab --tactical-survey  the mesh line for every installed level, the largest and the slowest
//!   rrlab --tactical-bake [--only LEVEL]...  the squad's maps of every mission, kept in the user's cache
//!   rrlab --map-audit [--only LEVEL]... [--out FILE] [--detail MATERIAL]...  every level and mission checked for
//!       textures, character parts and files the game cannot load, one report grouped by problem class
//!   rrlab --map-audit --census [--only LEVEL]... [--census-map NAME]... [--out FILE]  the feature census alone: every
//!       feature value the levels and missions use, ranked by how many use one the code does not handle; each
//!       --census-map lists one level's or mission's features
//!   rrlab --floor-reach [--only MISSION]... [--out FILE] [--game-dir DIR] [--jobs N]  each campaign mission's floors
//!       that the squad's walk grid and the planner do not reach from the insertion zones, what stands on them and why
//!       (a report only, see `floorreach`)
//!   rrlab --tactical-perf MAP [--team N] [--seconds S] [--asks N] [--work E,L] [--rays N] [--rooms-first]
//!                          what the squad's tactical maps, its planner and its lines cost a tick
//!   rrlab score ...        how the operatives die in a list of missions (see `score`)
//!   rrlab search --mission FILE...  a hunt with every team searching from the start: what the teams did to one
//!       another (see `search_lab`)
//!   rrlab pairs --mission FILE... --arm NAME=OFFLIST...  campaign missions in watch mode with parts of elite off,
//!       arm by arm, paired by seed (see `pair_lab`)
//!   rrlab campaign ...     every campaign mission played A to Z in watch mode, and why each did not win
//!   rrlab --uniform-shots UNIFORM --out DIR [--game-dir DIR] [--root DIR]... [--stamp S] [--rr PATH]  a uniform's eight
//!       turnaround shots for the launcher's GEAR (UNIFORM is its armour file, `medium_black.eq` or `medium_black`),
//!       drawn by rr headless; --root gives GEAR's own data folders, first searched first

use rogue_reborn::net::lab::{Tally, Tuning, fight, fight_with, internet, peek_with};
use rogue_reborn::net::link::Conditions;

fn usage(problem: &str) -> ! {
    if !problem.is_empty() {
        eprintln!("rrlab: {problem}");
    }
    eprintln!("usage: rrlab [--seconds N] [--tune] [--navigation MAP --bot-seed N --trace] [--perception-check] [--tactical MAP] [--tactical-survey] [--tactical-bake [--only LEVEL]...] [--map-audit [--only LEVEL]... [--out FILE] [--detail MATERIAL]... [--focus LEVEL]... [--census [--census-map NAME]...]]");
    eprintln!("       rrlab --floor-reach [--only MISSION]... [--out FILE] [--game-dir DIR] [--jobs N]");
    eprintln!("       rrlab --tactical-perf MAP [--team N] [--seconds S] [--asks N] [--work E,L] [--rays N] [--rooms-first]");
    eprintln!("       rrlab campaign [--game-dir DIR] [--campaign NAME]... [--only MISSION]... [--difficulty easy|medium|hard] [--ai original|elite] [--cheats \"WORDS\"] [--go auto|none] [--no-late-finish] [--orders FILE] [--seconds S] [--seeds N] [--jobs N] [--out FILE.json] [--check]");
    eprintln!("       rrlab score --maps FILE [--seeds N] [--seconds S] [--jobs N] [--ai original|elite] [--tactical] --out FILE.json");
    std::process::exit(if problem.is_empty() { 0 } else { 2 });
}

fn mean(xs: &[f32]) -> f32 {
    if xs.is_empty() { f32::NAN } else { xs.iter().sum::<f32>() / xs.len() as f32 }
}

/// The value `p` (0 to 1) of the way up the sorted values
fn percentile(xs: &[f32], p: f32) -> f32 {
    if xs.is_empty() {
        return f32::NAN;
    }
    let mut v = xs.to_vec();
    v.sort_by(f32::total_cmp);
    v[((v.len() - 1) as f32 * p).round() as usize]
}

fn percent(n: usize, of: usize) -> String {
    if of == 0 { "-".to_string() } else { format!("{:.0}%", 100.0 * n as f32 / of as f32) }
}

fn ms(s: f32) -> String {
    if s.is_nan() { "-".to_string() } else { format!("{:.0}", s * 1000.0) }
}

fn units(u: f32) -> String {
    if u.is_nan() { "-".to_string() } else { format!("{u:.0}") }
}

/// A row of hit figures: shots, agreement, hits honored and unseen, and the gap
fn hits(t: &Tally) -> String {
    format!("{:>6} {:>6} {:>8} {:>7} {:>5} {:>5}",
        t.shots, percent(t.agree, t.shots), percent(t.honored, t.seen_hits), percent(t.unseen, t.server_hits),
        units(mean(&t.gaps)), units(percentile(&t.gaps, 0.95)))
}

/// Each setting tried, against the costs it trades: how soon others are seen, and how often
/// they stand still for want of a snapshot
fn tune(seconds: f32) {
    let (lan, far, wifi) = (Conditions::lan(), internet(0.10), Conditions::wifi());
    println!("Tuning: the snapshot rate, and how far behind the newest snapshot others are shown (in");
    println!("snapshot intervals, and in ms). Advantage: the peeker's, both on the LAN and the peeker at");
    println!("100 ms. Still: frames in which the holder's view of the peeker stood still for want of a");
    println!("snapshot, the holder on the LAN, at 100 ms and on Wi-Fi. Agree: the holder on Wi-Fi.");
    println!("Up: the host's upload for 16 players (KB a second). {seconds:.0} s a peek.");
    println!();
    println!("{:>5} {:>6} {:>6} {:>9} {:>9} {:>7} {:>7} {:>7} {:>6} {:>6}", "rate", "delay", "ms", "adv LAN", "adv 100", "still", "100", "Wi-Fi", "agree", "up KB");
    for rate in [30.0f32, 60.0] {
        for delay in [1.0, 1.25, 1.5, 2.0, 3.0] {
            let t = Tuning { view_delay: delay, snapshot_rate: rate, ..Tuning::default() };
            let a = peek_with(t, lan, lan, seconds);
            let b = peek_with(t, lan, far, seconds);
            let c = peek_with(t, far, lan, seconds);
            let d = peek_with(t, wifi, lan, seconds);
            let up = fight_with(t, 14, 2, far, seconds.min(20.0)).upload;
            println!("{rate:>5.0} {delay:>6.2} {:>6.0} {:>9} {:>9} {:>7} {:>7} {:>7} {:>6} {:>6.0}",
                delay * 1000.0 / rate as f64, ms(mean(&a.advantage)), ms(mean(&b.advantage)),
                percent(a.holder.starved as usize, a.holder.frames as usize), percent(c.holder.starved as usize, c.holder.frames as usize),
                percent(d.holder.starved as usize, d.holder.frames as usize), percent(d.holder.agree, d.holder.shots), up / 1000.0);
        }
    }

    println!();
    println!("How far back the server looks at most. A shooter on Wi-Fi or at 300 ms against a peeker on");
    println!("the LAN: the shooter's agreement, and the peeker's hits behind cover and gap (mean, p95).");
    println!("Fights: 8 on the LAN and 2 on Wi-Fi, the Wi-Fi players' agreement and the LAN players' gap.");
    println!();
    println!("{:>7} {:>11} {:>7} {:>5} {:>5} {:>11} {:>7} {:>5} {:>5} {:>11} {:>5} {:>5}",
        "back ms", "Wi-Fi agree", "behind", "gap", "p95", "300 agree", "behind", "gap", "p95", "fight agree", "gap", "p95");
    for back in [0.25f32, 0.5, 0.75, 1.0] {
        let t = Tuning { max_rewind: back, ..Tuning::default() };
        let w = peek_with(t, wifi, lan, seconds);
        let x = peek_with(t, internet(0.30), lan, seconds);
        let f = fight_with(t, 8, 2, wifi, seconds);
        println!("{:>7.0} {:>11} {:>7} {:>5} {:>5} {:>11} {:>7} {:>5} {:>5} {:>11} {:>5} {:>5}", back * 1000.0,
            percent(w.holder.agree, w.holder.shots), percent(w.peeker.behind, w.peeker.gaps.len()), units(mean(&w.peeker.gaps)), units(percentile(&w.peeker.gaps, 0.95)),
            percent(x.holder.agree, x.holder.shots), percent(x.peeker.behind, x.peeker.gaps.len()), units(mean(&x.peeker.gaps)), units(percentile(&x.peeker.gaps, 0.95)),
            percent(f.remote.agree, f.remote.shots), units(mean(&f.lan.gaps)), units(percentile(&f.lan.gaps, 0.95)));
    }
}

/// The columns `tactical_maps` prints for a level, in order
const MESH_COLUMNS: &str = "places polys walk doorway ladder probe groups_grid groups_mesh largest_part build_ms bytes probe_ms door_probes uncarried path_ms_mean path_ms_p95 path_ms_max blocked_ms fingerprint key_ms first_ms cached_ms cache";

/// A level's maps as the squad's tactics build them, and what they cost
struct Maps {
    sim: rogue_reborn::sim::Sim,
    grid: rogue_reborn::sim::nav::Grid,
    mesh: rogue_reborn::sim::tactical::mesh::NavMesh,
    rooms: rogue_reborn::sim::tactical::rooms::Rooms,
    /// The mesh, its probed links and the room records, built (ms)
    build_ms: f64,
    /// What they hold
    bytes: usize,
    /// `MESH_COLUMNS`' values
    line: String,
}

/// The mesh, probed links and room records of the level at `path` over the squad's grid (from
/// its mission spawns and bases), timed: places, polygons, links by kind, parts of the grid and
/// of the mesh, the largest part's polygons, the build's time and size, the probes through a
/// doorway the grid did not link and of them those not carrying it (`probe::probes_through_doors`);
/// then 16 mesh paths
/// from the front of the grid's places to the back (mean, 95th percentile and most, ms), and one
/// to a goal of the start's part that nothing open reaches (behind unbroken glass or up a
/// one-way way), which searches all the part reaches ("-" when there is none)
fn tactical_maps(path: &str) -> Maps {
    use rogue_reborn::sim::tactical::{cache, mesh::{LinkKind, NavMesh}, rooms::{DoorEdge, RoomRecord, Rooms}, Tactical};
    use std::time::Instant;
    let (sim, grid) = squad_level(path);
    let began = Instant::now();
    let mut mesh = NavMesh::build(&grid);
    let probing = Instant::now();
    let probes = mesh.add_probe_links(&grid, &sim);
    let probe_ms = probing.elapsed().as_secs_f64() * 1000.0;
    let rooms = Rooms::build(&sim, &mesh);
    let build_ms = began.elapsed().as_secs_f64() * 1000.0;
    let bytes = mesh.estimated_bytes() + rooms.edges.capacity() * std::mem::size_of::<DoorEdge>()
        + rooms.edges.iter().map(|e| e.doors.capacity() * std::mem::size_of::<usize>()).sum::<usize>()
        + rooms.rooms.capacity() * std::mem::size_of::<RoomRecord>()
        + rooms.rooms.iter().map(|r| (r.polys.capacity() + r.edges.capacity()) * 4).sum::<usize>();
    let kinds = |f: fn(&LinkKind) -> bool| mesh.links.iter().filter(|l| f(&l.kind)).count();
    let mut grid_groups: Vec<u32> = (0..grid.len() as u32).map(|i| grid.group_of(i)).collect();
    grid_groups.sort_unstable();
    grid_groups.dedup();
    let mesh_groups = mesh.polys.iter().enumerate().filter(|(k, p)| p.group as usize == *k).count();
    // 16 paths, as the survey checks them
    let points: Vec<(u32, [f32; 3], u32)> = grid.points().step_by((grid.len() / 16).max(1)).collect();
    let mut times = Vec::new();
    for ((_, from, a), (_, to, b)) in points.iter().copied().zip(points.iter().rev().copied()).take(16) {
        let t = Instant::now();
        let way = mesh.path(&grid, &sim.world, from, &[a], to, &[b], &[]);
        if way.is_some() {
            times.push(t.elapsed().as_secs_f32() * 1000.0);
        }
    }
    // A goal joined to the start but past what is open: the first polygon of its part the start
    // reaches through no glass
    let blocked = points.first().and_then(|&(i, from, a)| {
        let start = mesh.poly_of(i)?;
        let mut seen = vec![false; mesh.polys.len()];
        seen[start as usize] = true;
        let mut todo = vec![start];
        while let Some(p) = todo.pop() {
            for l in mesh.links_from(p).iter().filter(|l| l.panes.is_empty()) {
                if !std::mem::replace(&mut seen[l.to as usize], true) {
                    todo.push(l.to);
                }
            }
        }
        let goal = (0..mesh.polys.len()).find(|&p| !seen[p] && mesh.joined(start, p as u32))?;
        let place = mesh.polys[goal].cells[0];
        let t = Instant::now();
        mesh.path(&grid, &sim.world, from, &[a], grid.at(place), &[grid.room_of(place)], &[])?;
        Some(t.elapsed().as_secs_f32() * 1000.0)
    });
    let doors = rogue_reborn::sim::tactical::probe::probes_through_doors(&mesh, &sim);
    let (door_probes, uncarried) = (doors.len(), doors.iter().filter(|t| !t.carried).count());
    let line = format!("{} {} {} {} {} {probes} {} {mesh_groups} {} {build_ms:.1} {bytes} {probe_ms:.1} {door_probes} {uncarried} {} {} {} {}",
        grid.len(), mesh.polys.len(), kinds(|k| *k == LinkKind::Walk), kinds(|k| matches!(k, LinkKind::Doorway(_))),
        kinds(|k| matches!(k, LinkKind::Ladder { .. })), grid_groups.len(), mesh.largest_part(),
        decimals(mean(&times), 3), decimals(percentile(&times, 0.95), 3), decimals(times.iter().copied().fold(f32::NAN, f32::max), 3),
        blocked.map_or("-".to_string(), |ms| format!("{ms:.3}")));
    let fingerprint = rogue_reborn::buildid::fnv(&[&mesh.fingerprint().to_le_bytes(), &rooms.fingerprint().to_le_bytes()]);
    // The maps as the squad loads them (`Tactical::build_in`): built into an empty cache, then
    // read back from it; "same" when both give the fingerprint of the build above and the mesh
    // read back is the built one byte for byte (its places' polygons and link starts too)
    let scratch = std::env::temp_dir().join(format!("rrlab-tactical-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let keyed = Instant::now();
    cache::key(&grid, &sim);
    let key_ms = keyed.elapsed().as_secs_f64() * 1000.0;
    let first = Tactical::build_in(&sim, &grid, Some(&scratch));
    let again = Tactical::build_in(&sim, &grid, Some(&scratch));
    let _ = std::fs::remove_dir_all(&scratch);
    let bytes_same = again.mesh.to_bytes() == mesh.to_bytes();
    let same = if !first.cached && again.cached && first.fingerprint() == fingerprint && again.fingerprint() == fingerprint && bytes_same { "same" } else { "DIFF" };
    let line = format!("{line} {fingerprint:016x} {key_ms:.1} {:.1} {:.1} {same}", first.built_ms, again.built_ms);
    Maps { sim, grid, mesh, rooms, build_ms, bytes, line }
}

fn decimals(x: f32, places: usize) -> String {
    if x.is_nan() { "-".to_string() } else { format!("{x:.places$}") }
}

/// The level at `path` and the squad's walk grid over it (from its mission spawns and bases)
fn squad_level(path: &str) -> (rogue_reborn::sim::Sim, rogue_reborn::sim::nav::Grid) {
    let setup = rogue_reborn::net::proto::Setup { map: path.to_string(), ..rogue_reborn::net::lab::demo_setup() };
    let sim = rogue_reborn::net::setup::build_sim(&setup).unwrap_or_else(|e| usage(&format!("{path}: {e:#}")));
    let grid = rogue_reborn::net::tactics::Navigation::for_squad(&sim, path, None).grid;
    (sim, grid)
}

/// `--tactical-bake`: the squad's maps of every mission played alone, built into the user's
/// cache (`cache::dir`) where they are not there yet. A mission's maps are over the grid the game
/// builds for it (`Navigation::for_squad_alone`, from where `Navigation::alone_feet` puts the
/// player and the plan's teams), so they are the ones play asks for. A line each: the mission's
/// file, the time (ms) and whether the maps were built or already kept. With `only`, the
/// missions of those levels alone (a level's name, as `cl04`).
fn tactical_bake(only: &[String]) {
    use rogue_reborn::mission;
    use rogue_reborn::net::tactics::Navigation;
    use rogue_reborn::sim::tactical::{cache, Tactical};
    use std::path::{Path, PathBuf};
    let Some(dir) = cache::dir() else { usage("no cache folder: set XDG_CACHE_HOME or HOME") };
    // Every mission's teams: its difficulty files, and the definitions that hold their own (a
    // training scenario's), by level. Lone Wolf has no team.
    let mut by_level: std::collections::BTreeMap<PathBuf, Vec<PathBuf>> = std::collections::BTreeMap::new();
    for file in rogue_reborn::gamedata::list("data/mission") {
        let ext = file.extension().map_or_else(String::new, |e| e.to_string_lossy().to_lowercase());
        let teams = ext == "mdf" || (["mis", "hrc", "asl", "def", "rcn", "lwf", "tht"].contains(&ext.as_str())
            && std::fs::read(&file).is_ok_and(|b| String::from_utf8_lossy(&b).lines().any(|l| l.trim() == "BeginTeams")));
        if !teams || mission::kind_of(&file).alone() {
            continue;
        }
        let Some(map) = mission::map_of(&file) else { continue };
        let name = map.file_stem().map_or_else(String::new, |n| n.to_string_lossy().to_lowercase());
        if only.is_empty() || only.iter().any(|o| o.eq_ignore_ascii_case(&name)) {
            by_level.entry(map).or_default().push(file);
        }
    }
    if by_level.is_empty() {
        usage("no missions installed under data/mission");
    }
    println!("mission ms maps");
    for (map, files) in by_level {
        let path = map.to_string_lossy().into_owned();
        let setup = rogue_reborn::net::proto::Setup { map: path.clone(), ..rogue_reborn::net::lab::demo_setup() };
        let mut sim = match rogue_reborn::net::setup::build_sim(&setup) {
            Ok(sim) => sim,
            Err(e) => {
                eprintln!("{path}: {e:#}");
                continue;
            }
        };
        // The ladders and the floors and walls a live game has, so that the grid is the one a game builds
        sim.use_live_ladders(&[]);
        sim.set_original_slopes(rogue_reborn::recording::live_original_slopes());
        // Its cover is looked over from the eyes a live game has
        sim.set_eye_heights(rogue_reborn::recording::live_eye_heights(&[]));
        // And the floors it stands on
        sim.set_stair_floor_fix(rogue_reborn::recording::live_stair_floor_fix(&[]));
        let spawns = rogue_reborn::levels::find_mission_spawns(Path::new(&path));
        for file in files {
            // The teams as a live game starts them. A team with several start places starts at one
            // picked from the game's seed, which is not known here: every plan the game ships has
            // one place a team, so any seed gives the same spot; a mod's plan with several may
            // start elsewhere, and its maps are then built when the game asks for them
            let plan = mission::insertion_of(&file, rogue_reborn::plan::StartRule::live(0));
            // Alone, a squad plays a plan or against terrorists: a mission with neither (a
            // multiplayer one's) has no maps to keep
            let terrorists = mission::read(&file).is_ok_and(|teams| teams.iter().any(|t| t.terrorists && !t.members.is_empty()));
            if plan.is_none() && !terrorists {
                continue;
            }
            // The game finds where the player starts before the live rule of the listed floors is on: so does this, or a
            // start over a face that list leaves out is another height, and the kept walk grid another file
            sim.set_stair_floor_fix(false);
            let found = Navigation::alone_feet(&sim.world, plan.as_ref(), &spawns, 0, |p| sim.room_with_floor(p));
            sim.set_stair_floor_fix(rogue_reborn::recording::live_stair_floor_fix(&[]));
            let Some((feet, from_plan)) = found else {
                println!("{} - no start", file.display());
                continue;
            };
            // This mission's vehicles, standing where the game has them when it makes the grid, and no other mission's
            sim.set_vehicle_rule(false);
            sim.set_vehicle_rule(rogue_reborn::recording::live_vehicles(&[]));
            sim.load_vehicles(&file);
            let grid = Navigation::for_squad_alone(&sim, &path, feet, plan.as_ref().filter(|_| from_plan)).grid;
            let maps = Tactical::build_in(&sim, &grid, Some(&dir));
            println!("{} {:.1} {}", file.display(), maps.built_ms, if maps.cached { "kept" } else { "built" });
        }
    }
    println!("cache: {}", dir.display());
}

/// `tactical_maps` for every installed level, a line each, then the largest by places and the
/// slowest build
fn tactical_survey() {
    let levels = rogue_reborn::levels::list_levels();
    if levels.is_empty() {
        usage("no levels installed under data/map");
    }
    println!("level {MESH_COLUMNS}");
    let (mut largest, mut slowest): (Option<(usize, String)>, Option<(f64, String)>) = (None, None);
    let (mut builds, mut most_bytes) = (Vec::new(), 0usize);
    for (_, _, path) in levels {
        let path = path.to_string_lossy().into_owned();
        let maps = tactical_maps(&path);
        println!("{path} {}", maps.line);
        let places = maps.grid.len();
        if largest.as_ref().is_none_or(|l| places > l.0) {
            largest = Some((places, path.clone()));
        }
        if slowest.as_ref().is_none_or(|s| maps.build_ms > s.0) {
            slowest = Some((maps.build_ms, path.clone()));
        }
        builds.push(maps.build_ms as f32);
        most_bytes = most_bytes.max(maps.bytes);
    }
    let (largest, slowest) = (largest.unwrap(), slowest.unwrap());
    println!("largest by places: {} ({} places)", largest.1, largest.0);
    println!("slowest build: {} ({:.1} ms)", slowest.1, slowest.0);
    println!("build ms over {} levels: mean {:.1}, max {:.1}; most bytes {most_bytes} ({:.2} MiB)", builds.len(), mean(&builds),
        builds.iter().copied().fold(0.0, f32::max), most_bytes as f64 / 1048576.0);
}

/// The level's maps (`tactical_maps`) and its cover map (the squad's grid from its mission spawns,
/// scanned from the first): its points, what a point's probes cost (mean and 95th percentile,
/// one point at a time), and the scan in slices of `COVER_RAYS_PER_TICK`: each slice's cost and
/// how many ticks (and game seconds) the whole level takes
fn tactical_report(path: &str) {
    use rogue_reborn::sim::tactical::cover::{CoverMap, COVER_RAYS_PER_TICK, RAYS_PER_POINT};
    use std::time::Instant;
    let Maps { sim, grid, mesh, rooms, line: maps, .. } = tactical_maps(path);
    let up = sim.world.params().step_up;
    let origin = rogue_reborn::levels::find_mission_spawns(std::path::Path::new(path)).into_iter()
        .find_map(|p| sim.world.ground_at(p[0], p[2], p[1] + up).map(|y| [p[0], y, p[2]]));
    let began = Instant::now();
    let fresh = || CoverMap::candidates(&grid, &mesh, &rooms, origin, &sim.world);
    let mut map = fresh();
    let candidates_ms = began.elapsed().as_secs_f64() * 1000.0;
    let mut points = Vec::new();
    while !map.complete() {
        let t = Instant::now();
        map.scan(&sim.world, &grid, RAYS_PER_POINT);
        points.push(t.elapsed().as_secs_f32() * 1e6);
    }
    let mut map = fresh();
    let mut slices = Vec::new();
    while !map.complete() {
        let t = Instant::now();
        map.scan(&sim.world, &grid, COVER_RAYS_PER_TICK);
        slices.push(t.elapsed().as_secs_f32() * 1e6);
    }
    println!("{MESH_COLUMNS} cover_points candidates_ms cover_point_us point_us_p95 rays_per_tick slice_us slice_us_p95 slice_us_max full_scan_ticks full_scan_s");
    println!("{maps} {} {candidates_ms:.1} {:.2} {:.2} {COVER_RAYS_PER_TICK} {:.1} {:.1} {:.1} {} {:.2}", map.points.len(),
        mean(&points), percentile(&points, 0.95), mean(&slices), percentile(&slices, 0.95), slices.iter().copied().fold(0.0, f32::max),
        slices.len(), slices.len() as f32 * rogue_reborn::sim::TICK);
}

/// The level `name` names: a map file, or a level's name as `data/map` lists it (any case)
fn level_path(name: &str) -> String {
    if std::path::Path::new(name).is_file() {
        return name.to_string();
    }
    rogue_reborn::levels::list_levels().into_iter().map(|(_, _, p)| p)
        .find(|p| p.file_stem().is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(name)))
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| usage(&format!("no level {name} under data/map")))
}

/// Mean, 95th percentile and most of `xs`, three decimals
fn spread(xs: &[f32]) -> String {
    format!("{} {} {}", decimals(mean(xs), 3), decimals(percentile(xs, 0.95), 3), decimals(xs.iter().copied().fold(f32::NAN, f32::max), 3))
}

/// What `--tactical-perf` asks of the squad's planner and lines, and the slices it gives them
struct PerfLoad {
    /// Paths asked a second
    asks: f32,
    /// The planner's work a tick, when not `WORK_PER_TICK`
    work: Option<rogue_reborn::sim::tactical::planner::Work>,
    /// The lines' rays a tick, when not `LINE_RAYS_PER_TICK`
    rays: Option<u32>,
    rooms_first: bool,
}

/// `--tactical-perf`: the level's mission played by the scripted lead with a team of `team`
/// (topped up from the mission's spawns when its plan gives fewer) for `seconds` with the squad's
/// tactical maps on, built at the mission's load. Prints the build, the upkeep a tick (the cover
/// scan's slice, the sensing, the records' aging and the radio: `Squad::tactical_upkeep`), and
/// a stand-in for the load the coming AI puts on the maps: `load.asks` paths a second from the
/// members' feet to places of the grid, asked of the squad's planner, and a batch of 8 exposures
/// and 2 cover queries of 8 points against the threats the team's record knows, asked of its
/// lines each time the last batch is answered. Both are worked by the squad's own tick, a
/// counted slice a tick: the report is their cost a tick, the work done, the ticks from asking
/// to the answer, and the queue's length. Wall-clock times, in ms; nothing here changes play.
fn tactical_perf(name: &str, team: usize, seconds: f32, load: &PerfLoad) {
    use rogue_reborn::sim::tactical::exposure::{exposure, Threat};
    use rogue_reborn::sim::tactical::planner::{line_clear, LineQuery, PathRequest, PathState, LINE_RAYS_PER_TICK};
    use std::time::Instant;
    let path = level_path(name);
    let mission = rogue_reborn::mission::find(std::path::Path::new(&path), rogue_reborn::mission::Difficulty::Medium)
        .unwrap_or_else(|| usage(&format!("{path}: no mission for it")));
    let m = rogue_reborn::score::Mission { label: name.to_string(), file: mission };
    let mut game = rogue_reborn::score::mission_game(&m, 1).unwrap_or_else(|e| usage(&format!("{path}: {e}")));
    let have = game.squad.members().len();
    if have < team {
        let spawns = rogue_reborn::levels::find_mission_spawns(std::path::Path::new(&path));
        game.squad.enlist(&mut game.sim, game.slot, &spawns, team - have);
    }
    let began = Instant::now();
    game.squad.tactical_on = true;
    game.squad.build_tactical(&game.sim, game.slot);
    let load_ms = began.elapsed().as_secs_f64() * 1000.0;
    let built_ms = game.squad.tactical().map_or(f64::NAN, |t| t.maps.built_ms);
    game.squad.time_thinking();
    let Some(planner) = game.squad.planner_mut() else { usage(&format!("{path}: no walk grid for the squad")) };
    if let Some(w) = load.work {
        planner.per_tick = w;
    }
    let work = planner.per_tick;
    let lines = game.squad.lines_mut().unwrap();
    lines.per_tick = load.rays.or(lines.per_tick);
    lines.rooms_first = load.rooms_first;
    let rays_per_tick = lines.per_tick.unwrap_or(LINE_RAYS_PER_TICK);
    let mut slot = game.slot;
    let (mut upkeep, mut scanning, mut scanned_all) = (Vec::new(), Vec::new(), Vec::new());
    // The planner's and the lines' cost a tick, and the same on the ticks they had work
    let (mut paths_ms, mut busy_ms, mut lines_ms, mut lines_busy_ms, mut both_ms) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut expansions, mut legs, mut rays, mut queue) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    // Each request asked and not yet answered: id, the tick asked, and by whom
    let mut asked: Vec<(u32, usize, usize)> = Vec::new();
    let (mut latency, mut to_goal, mut closest, mut failed, mut replaced, mut total) = (Vec::new(), 0usize, 0usize, 0usize, 0usize, 0usize);
    // The lines' batches: the ids of the one asked and its tick, the ticks each took, and the
    // cost of the same batch asked at once (the plain ray, and the rooms first)
    let (mut batch, mut batch_latency, mut at_once_plain, mut at_once_rooms): (Option<(Vec<u32>, usize)>, Vec<f32>, Vec<f32>, Vec<f32>) = (None, Vec::new(), Vec::new(), Vec::new());
    let mut threats_seen = 0usize;
    // The planner's slowest tick, and the work it did
    let mut slowest = (0.0f32, rogue_reborn::sim::tactical::planner::Work::default());
    let mut lcg: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut due = 0.0f32;
    let ticks = (seconds / rogue_reborn::sim::TICK).round() as usize;
    for tick in 0..ticks {
        let input = game.lead.think(&game.sim, game.nav.as_ref(), slot, &rogue_reborn::net::client::Frame::default(), rogue_reborn::net::round::RoundState::default());
        let done = game.squad.tactical().is_some_and(|t| t.cover.complete());
        let busy = game.squad.planner().is_some_and(|p| !p.idle());
        let lines_busy = game.squad.lines().is_some_and(|l| l.waiting() > 0);
        game.squad.tick(&mut game.sim, slot, input);
        if let Some(next) = game.squad.hand_over(&mut game.sim, slot) {
            slot = next;
        }
        let ms = game.squad.tactical_upkeep().unwrap_or_default().as_secs_f32() * 1000.0;
        upkeep.push(ms);
        if done { scanned_all.push(ms) } else { scanning.push(ms) }
        let (p, l) = game.squad.tactical_planning().unwrap_or_default();
        let (p, l) = (p.as_secs_f32() * 1000.0, l.as_secs_f32() * 1000.0);
        paths_ms.push(p);
        lines_ms.push(l);
        both_ms.push(p + l);
        if busy { busy_ms.push(p) }
        if lines_busy { lines_busy_ms.push(l) }
        let Some(planner) = game.squad.planner() else { continue };
        let spent = planner.spent();
        if p > slowest.0 {
            slowest = (p, spent);
        }
        expansions.push(spent.expansions as f32);
        legs.push(spent.body_checks as f32);
        rays.push(game.squad.lines().map_or(0, |l| l.spent()) as f32);
        // The answers come in
        asked.retain(|&(id, at, _)| match planner.state(id) {
            PathState::Waiting | PathState::Working => true,
            s => {
                latency.push((tick - at) as f32);
                match s {
                    PathState::Done(_) => to_goal += 1,
                    PathState::Closest(..) => closest += 1,
                    _ => failed += 1,
                }
                false
            }
        });
        // The next batch of lines once the last is answered
        let sim = &game.sim;
        if let Some((ids, at)) = &batch {
            if game.squad.lines().unwrap().waiting() == 0 {
                batch_latency.push((tick - at) as f32);
                for &id in ids {
                    game.squad.lines_mut().unwrap().take(id);
                }
                batch = None;
            }
        }
        let st_points: Vec<[f32; 3]> = game.squad.tactical().map_or(Vec::new(), |t| t.cover.points.iter().map(|c| c.at).collect());
        let feet: Vec<(usize, [f32; 3])> = game.squad.teams().flat_map(|t| t.members().iter().map(|m| m.slot)).chain([slot])
            .filter(|&s| sim.players[s].active && sim.players[s].hp > 0.0).map(|s| (s, sim.players[s].player.pos)).collect();
        if batch.is_none() {
            let params = *sim.world.params();
            // A contact is kept at its feet: its eye is a standing eye over them
            let up = params.eye(false);
            let threats: Vec<Threat> = game.squad.sightings().map_or(Vec::new(), |s| s.contacts().iter().filter_map(|c| c.samples.last())
                .map(|s| Threat { eye: [s.1[0], s.1[1] + up, s.1[2]], firsthand: true }).collect());
            threats_seen += usize::from(!threats.is_empty());
            let eyes = [params.eye(true), params.eye(false)];
            let mut questions = Vec::new();
            for k in 0..8 {
                let at = if k < feet.len() { feet[k].1 } else if !st_points.is_empty() { st_points[(k * 7919) % st_points.len()] } else { break };
                questions.push(LineQuery::Exposure { feet: at, eyes, threats: threats.clone() });
            }
            let eyes_of: Vec<[f32; 3]> = threats.iter().map(|t| t.eye).collect();
            for f in feet.iter().take(2) {
                questions.push(LineQuery::Cover { near: f.1, within: 600.0, threats: eyes_of.clone(), k: 8 });
            }
            // Now and then, the same batch asked at once, the plain ray and the rooms first
            if tick % 20 == 0 && !threats.is_empty() {
                let cover = &game.squad.tactical().unwrap().cover;
                for (rooms_first, out) in [(false, &mut at_once_plain), (true, &mut at_once_rooms)] {
                    let t = Instant::now();
                    for q in &questions {
                        match q {
                            LineQuery::Exposure { feet, eyes, threats } => { let _ = exposure(*feet, *eyes, threats, |a, b| line_clear(sim, a, b, rooms_first)); }
                            LineQuery::Cover { near, within, threats, k } => { let _ = cover.best_against(*near, *within, threats, *k, |a, b| line_clear(sim, a, b, rooms_first)); }
                        }
                    }
                    out.push(t.elapsed().as_secs_f32() * 1000.0);
                }
            }
            let lines = game.squad.lines_mut().unwrap();
            batch = Some((questions.into_iter().map(|q| lines.ask(q)).collect(), tick));
        }
        // Paths asked, `asks` a second: from a member's feet (each in turn) to a place of the grid
        due += load.asks * rogue_reborn::sim::TICK;
        let grid_len = game.squad.tactical().map_or(0, |t| t.nav.grid.len());
        while due >= 1.0 && !feet.is_empty() && grid_len > 0 {
            due -= 1.0;
            lcg = lcg.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let (by, from) = feet[total % feet.len()];
            let to = game.squad.tactical().unwrap().nav.grid.at((lcg >> 11) as u32 % grid_len as u32);
            // A member's newer request replaces its older one
            if let Some(k) = asked.iter().position(|a| a.2 == by) {
                asked.remove(k);
                replaced += 1;
            }
            let id = game.squad.planner_mut().unwrap().ask(PathRequest { id: 0, from, to, by });
            asked.push((id, tick, by));
            total += 1;
        }
        queue.push(game.squad.planner().map_or(0, |p| p.waiting()) as f32);
    }
    let points = game.squad.tactical().map_or(0, |t| t.cover.points.len());
    let scanned = game.squad.tactical().map_or(0, |t| t.cover.points.iter().filter(|c| c.probes.is_some()).count());
    let members: usize = game.squad.teams().map(|t| t.members().len()).sum();
    println!("{path}: {members} members over {} teams, {ticks} ticks ({seconds:.0} s), mission {}", game.squad.teams().count(), m.file.display());
    println!("load: maps built in {built_ms:.1} ms (mesh, probes, rooms), with the cover candidates {load_ms:.1} ms; mesh {:.2} MiB",
        game.squad.tactical().map_or(0, |t| t.maps.mesh.estimated_bytes()) as f64 / 1048576.0);
    println!("cover: {scanned} of {points} points scanned");
    println!("upkeep ms a tick (mean p95 max): {}", spread(&upkeep));
    println!("  while the cover scan runs, {} ticks (mean p95 max): {}", scanning.len(), spread(&scanning));
    println!("  after it is done, {} ticks (mean p95 max): {}", scanned_all.len(), spread(&scanned_all));
    println!("planner: {} expansions and {} body checks a tick, {:.1} paths asked a second", work.expansions, work.body_checks, load.asks);
    println!("  ms a tick (mean p95 max): {}, p99 {:.3}; on the {} ticks with a request waiting: {}, p99 {:.3}",
        spread(&paths_ms), percentile(&paths_ms, 0.99), busy_ms.len(), spread(&busy_ms), percentile(&busy_ms, 0.99));
    println!("  work a tick (mean p95 max): expansions {}, body checks {}", spread(&expansions), spread(&legs));
    println!("  the slowest tick: {:.3} ms, {} expansions and {} body checks", slowest.0, slowest.1.expansions, slowest.1.body_checks);
    println!("  asked {total}: answered {} ({to_goal} to the goal, {closest} closest, {failed} with no start), replaced by a newer {replaced}, waiting at the end {}",
        latency.len(), asked.len());
    println!("  ticks from asking to the answer (mean p95 max): {}", spread(&latency));
    println!("  requests waiting a tick (mean p95 max): {}", spread(&queue));
    println!("lines: {rays_per_tick} rays a tick, rooms first {}", load.rooms_first);
    println!("  ms a tick (mean p95 max): {}; on the {} ticks with a question waiting: {}", spread(&lines_ms), lines_busy_ms.len(), spread(&lines_busy_ms));
    println!("  rays a tick (mean p95 max): {}", spread(&rays));
    println!("  batches of 8 exposures and 2 cover queries answered {}, ticks a batch (mean p95 max): {}; ticks with a known threat: {threats_seen}", batch_latency.len(), spread(&batch_latency));
    println!("  a batch asked at once, ms (mean p95 max): the plain ray {}; the rooms first {}", spread(&at_once_plain), spread(&at_once_rooms));
    println!("planner and lines ms a tick (mean p95 max): {}", spread(&both_ms));
}

/// `rrlab score`: plays each mission of a list with a scripted lead and its team, once a seed, and
/// writes how the operatives died (see `score`; `--tactical` plays with the tactical maps and checks cover from them). One mission's first seed is played twice first,
/// and the two fight logs must be the same, byte for byte. The report's wall-clock timings
/// (`score::WALL_CLOCK`) are no part of the logs, and differ from run to run.
/// `--ai elite` plays the elite team (with the tactical maps), `--elite-off LIST` leaves parts of it
/// off, `--player-senses on|off` says whether it counts the player's senses (default off, as the
/// setting), `--original-brain on|off` whether characters fight by the original's own rules
/// (default on, as a live game; `Sim::original_brain`), and `--vs-original` also plays the original over the same missions and seeds, writes
/// its report beside the elite's and a verdict (`score::pass_bar`), and exits 3 on a miss.
fn score(args: &[String]) {
    use rogue_reborn::score::{self, Ai};
    let fail = |problem: &str| -> ! {
        eprintln!("rrlab score: {problem}");
        eprintln!("usage: rrlab score --maps FILE [--seeds N] [--seconds S] [--jobs N] [--ai original|elite] [--elite-off LIST] [--player-senses on|off] [--original-brain on|off] [--vs-original] [--tactical] --out FILE.json");
        std::process::exit(2);
    };
    let (mut maps, mut out, mut seeds, mut seconds, mut jobs, mut ai, mut tactical) = (None, None, 10usize, 300.0f32, 1usize, Ai::Original, false);
    let (mut elite_off, mut player_senses, mut vs_original, mut original_brain) = (String::new(), false, false, true);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().unwrap_or_else(|| fail(&format!("{arg} expects a value")));
        match arg.as_str() {
            "--maps" => maps = Some(value()),
            "--out" => out = Some(value()),
            "--seeds" => seeds = value().parse().ok().filter(|&n| n > 0).unwrap_or_else(|| fail("--seeds expects a positive integer")),
            "--seconds" => seconds = value().parse().ok().filter(|s: &f32| s.is_finite() && *s > 0.0).unwrap_or_else(|| fail("--seconds expects a positive number")),
            "--jobs" => jobs = value().parse().ok().filter(|&n| n > 0).unwrap_or_else(|| fail("--jobs expects a positive integer")),
            "--ai" => ai = match value().as_str() {
                "original" => Ai::Original,
                "elite" => Ai::Elite,
                other => fail(&format!("--ai is original or elite, not {other}")),
            },
            "--elite-off" => elite_off = value(),
            "--player-senses" => player_senses = match value().as_str() {
                "on" => true,
                "off" => false,
                other => fail(&format!("--player-senses is on or off, not {other}")),
            },
            "--original-brain" => original_brain = match value().as_str() {
                "on" => true,
                "off" => false,
                other => fail(&format!("--original-brain is on or off, not {other}")),
            },
            "--vs-original" => vs_original = true,
            "--tactical" => tactical = true,
            "--help" | "-h" => fail(""),
            other => fail(&format!("unknown option {other}")),
        }
    }
    let switches = score::elite_switches(&elite_off, player_senses).unwrap_or_else(|e| fail(&format!("--elite-off: {e}")));
    if vs_original && ai != Ai::Elite {
        fail("--vs-original judges the elite, so it needs --ai elite");
    }
    // The elite's cover checks need the maps; the verdict's two sides are judged the same way
    if ai == Ai::Elite {
        tactical = true;
    }
    let maps = maps.unwrap_or_else(|| fail("--maps is needed"));
    let out = out.unwrap_or_else(|| fail("--out is needed"));
    let text = std::fs::read_to_string(&maps).unwrap_or_else(|e| fail(&format!("{maps}: {e}")));
    let missions = score::parse_missions(&text).unwrap_or_else(|e| fail(&format!("{maps}: {e}")));
    if missions.is_empty() {
        fail(&format!("{maps} lists no missions"));
    }
    // The build's commit, as `tools/remote.sh` or the checkout stamped it
    let build = option_env!("GIT_HASH").unwrap_or("unknown");

    // Plays every mission at every seed with `ai`, `jobs` at a time, after the same seed twice
    // (the logs must not differ); returns the runs and the determinism check's words
    let play_all = |ai: Ai| -> (Vec<(score::Mission, u64, score::Played)>, String) {
        let play = |m: &score::Mission, seed: u64| -> score::Played {
            let game = score::mission_game_brain(m, seed, ai, switches, original_brain).unwrap_or_else(|e| {
                eprintln!("rrlab score: {}: {e}", m.label);
                std::process::exit(1);
            });
            score::play_with(game, seconds, tactical)
        };
        let (a, b) = (play(&missions[0], 1), play(&missions[0], 1));
        let (la, lb) = (a.log.to_jsonl(), b.log.to_jsonl());
        if la != lb {
            let at = la.lines().zip(lb.lines()).position(|(x, y)| x != y).unwrap_or(la.lines().count().min(lb.lines().count()));
            eprintln!("rrlab score: DETERMINISM CHECK FAILED ({}): {} seed 1 played twice gave different fight logs ({} and {} events), first difference at event {at}:",
                ai.name(), missions[0].label, a.log.events.len(), b.log.events.len());
            eprintln!("  {}", la.lines().nth(at).unwrap_or("(ended)"));
            eprintln!("  {}", lb.lines().nth(at).unwrap_or("(ended)"));
            std::process::exit(1);
        }
        let determinism = format!("{} seed 1 played twice: the same {} events, {} bytes", missions[0].label, a.log.events.len(), la.len());
        println!("determinism ({}): {determinism}", ai.name());

        // Every mission at every seed, `jobs` at a time; the first is played already
        let mut todo: Vec<(usize, u64)> = (0..missions.len()).flat_map(|m| (1..=seeds as u64).map(move |s| (m, s))).collect();
        todo.retain(|&t| t != (0, 1));
        let mut runs: Vec<(usize, u64, score::Played)> = vec![(0, 1, a)];
        let next = std::sync::Mutex::new(todo.into_iter());
        let done = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..jobs {
                s.spawn(|| loop {
                    let Some((m, seed)) = next.lock().unwrap().next() else { break };
                    let p = play(&missions[m], seed);
                    println!("{} {} seed {seed}: {}, {} operatives down, {}/{} terrorists down, {:.0} s", ai.name(), missions[m].label, p.outcome, p.deaths.len(), p.terrorists_down, p.terrorists, p.seconds);
                    done.lock().unwrap().push((m, seed, p));
                });
            }
        });
        runs.extend(done.into_inner().unwrap());
        runs.sort_by_key(|r| (r.0, r.1));
        let runs: Vec<(score::Mission, u64, score::Played)> = runs.into_iter().map(|(m, s, p)| (missions[m].clone(), s, p)).collect();
        if tactical {
            let bare = runs.iter().filter(|r| r.2.tactical_ms.is_empty()).count();
            if bare > 0 {
                eprintln!("rrlab score: WARNING: the tactical maps were asked but did not attach in {bare} of {} runs (no walk grid): those were judged without the cover map", runs.len());
            }
        }
        (runs, determinism)
    };
    let write = |ai: Ai, runs: &[(score::Mission, u64, score::Played)], determinism: &str, file: &str| {
        let json = score::report(runs, seconds, seeds, &score::Made { ai, player_senses: switches.player_senses, build, jobs, determinism });
        std::fs::write(file, &json).unwrap_or_else(|e| fail(&format!("{file}: {e}")));
        println!("{}", score::summary(runs));
        println!("wrote {file}");
    };

    let (runs, determinism) = play_all(ai);
    write(ai, &runs, &determinism, &out);
    if vs_original {
        let (original, determinism) = play_all(Ai::Original);
        let stem = out.strip_suffix(".json").unwrap_or(&out);
        write(Ai::Original, &original, &determinism, &format!("{stem}-original.json"));
        let verdict = score::pass_bar(&score::bar_inputs(&original), &score::bar_inputs(&runs));
        let text: String = verdict.lines.iter().map(|l| format!("{l}\n")).collect();
        let text = format!("{}\n{text}", if verdict.pass { "the bar is met" } else { "the bar is missed" });
        let file = format!("{stem}-verdict.txt");
        std::fs::write(&file, &text).unwrap_or_else(|e| fail(&format!("{file}: {e}")));
        print!("{text}");
        println!("wrote {file}");
        if !verdict.pass {
            std::process::exit(3);
        }
    }
}

/// `rrlab --floor-reach`: each campaign mission's floors that its squad and the planner do not reach (see
/// `floorreach`). With a game folder, the missions of each of its campaign packs, with the mods as the game loads
/// them; else those of data/. A mission that cannot be surveyed is named and left out.
fn floor_reach(game_dir: Option<&str>, only: &[String], jobs: usize, out: Option<&str>) {
    use rogue_reborn::{campaign_run as run, floorreach, mission::Difficulty};
    let root = game_dir.map(|d| std::path::absolute(d).unwrap_or_else(|_| d.into()));
    let names = root.as_ref().map_or_else(|| vec!["data".to_string()], |r| rogue_reborn::gamedata::campaign_names(r));
    let mut report = format!("# Floor reach\n\n{}\n", floorreach::legend());
    let mut done = std::collections::HashSet::new();
    for name in &names {
        if let Some(r) = &root {
            rogue_reborn::gamedata::set_root(r.clone(), rogue_reborn::gamedata::Play::Campaign(name));
        }
        let list = match run::missions(Difficulty::Medium, only) {
            Ok(l) => l,
            Err(e) => {
                report += &format!("\n# {name}\n\nLeft out: {e}\n");
                continue;
            }
        };
        // A mission two packs list is surveyed once
        let list: Vec<_> = list.into_iter().filter(|(stem, _)| done.insert(stem.to_lowercase())).collect();
        report += &format!("\n# {name}: {} missions\n", list.len());
        let next = std::sync::atomic::AtomicUsize::new(0);
        let found = std::sync::Mutex::new(vec![String::new(); list.len()]);
        std::thread::scope(|s| {
            for _ in 0..jobs {
                s.spawn(|| loop {
                    let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((stem, mission)) = list.get(k) else { break };
                    let began = std::time::Instant::now();
                    let part = match mission {
                        Err(e) => Err(e.clone()),
                        Ok(m) => std::panic::catch_unwind(|| floorreach::mission(&m.file)).unwrap_or_else(|_| Err("the survey crashed".to_string())),
                    };
                    let part = part.map_or_else(|e| format!("## {stem}\n\nLeft out: {e}\n"), |r| r.render());
                    eprintln!("{name} {stem}: {:.0} s", began.elapsed().as_secs_f32());
                    found.lock().unwrap()[k] = part;
                });
            }
        });
        for part in found.into_inner().unwrap() {
            report += "\n";
            report += &part;
        }
    }
    match out {
        Some(path) => std::fs::write(path, report).unwrap_or_else(|e| usage(&format!("{path}: {e}"))),
        None => print!("{report}"),
    }
}

/// `rrlab search`: each mission, a hunt, played with the teams all searching from the start (see
/// `search_lab`), a line a run
fn search(args: &[String]) {
    use rogue_reborn::search_lab as lab;
    let fail = |problem: &str| -> ! {
        eprintln!("rrlab search: {problem}");
        eprintln!("usage: rrlab search --mission FILE... [--game-dir DIR] [--teams N] [--size N] [--terrorists N] [--seeds N] [--first-seed N] [--seconds S] [--jobs N] [--events DIR] [--elite-off LIST] [--flashbangs] [--clip] [--clearance]");
        std::process::exit(2);
    };
    let (mut missions, mut o, mut seeds, mut jobs) = (Vec::new(), lab::Options::default(), 1u64, 1usize);
    let mut first = 1u64;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if arg == "--clip" {
            o.clip = true;
            continue;
        }
        if arg == "--clearance" {
            o.clearance = true;
            continue;
        }
        if arg == "--flashbangs" {
            o.flashbangs = true;
            continue;
        }
        let value = it.next().unwrap_or_else(|| fail(&format!("{arg} expects a value")));
        let number = || value.parse::<usize>().ok().filter(|&n| n > 0).unwrap_or_else(|| fail(&format!("{arg} expects a positive integer")));
        match arg.as_str() {
            "--mission" => missions.push(rogue_reborn::score::Mission { label: value.trim_end_matches(".tht").to_string(), file: value.into() }),
            "--teams" => o.teams = number() as u32,
            "--size" => o.size = number(),
            "--terrorists" => o.terrorists = number(),
            "--seeds" => seeds = number() as u64,
            "--first-seed" => first = number() as u64,
            "--seconds" => o.seconds = number() as f32,
            "--jobs" => jobs = number(),
            "--events" => o.events = Some(value.into()),
            "--elite-off" => o.elite_off = value.clone(),
            // An installed game, its mods as the menus load them; else data/
            "--game-dir" => rogue_reborn::gamedata::set_root(std::path::absolute(value).unwrap_or_else(|_| value.into()), rogue_reborn::gamedata::Play::Menus),
            other => fail(&format!("unknown option {other}")),
        }
    }
    let todo: Vec<(usize, u64)> = (0..missions.len()).flat_map(|m| lab::seed_range(first, seeds).map(move |s| (m, s))).collect();
    let next = std::sync::Mutex::new(todo.into_iter());
    let done = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| loop {
                let Some((m, seed)) = next.lock().unwrap().next() else { break };
                match lab::play(&missions[m], seed, &o) {
                    Ok(run) => done.lock().unwrap().push((m, seed, run)),
                    Err(e) => eprintln!("rrlab search: {} seed {seed}: {e}", missions[m].label),
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|r| (r.0, r.1));
    let mut all = rogue_reborn::sim::clearance::Clipping::default();
    for (_, _, run) in done {
        println!("{}", run.line());
        if let Some(clip) = run.clip {
            println!("clipping {} seed {}, mean tick {:.2} ms\n{}", run.mission, run.seed, run.tick_ms, clip.report());
            all.join(clip);
        }
    }
    if o.clip {
        println!("clipping all\n{}", all.report());
    }
}

/// `rrlab pairs`: each mission at each seed once for every `--arm`, and the arms' table (see `pair_lab`)
/// `rrlab entries`: each doorway the elite teams walk through in one round of each mission, and what
/// the entry planner did there (`pair_lab::census`)
fn entries(args: &[String]) {
    use rogue_reborn::pair_lab as lab;
    let (mut missions, mut terrorists, mut seconds) = (Vec::new(), None, 300.0f32);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let value = it.next().expect("each option takes a value");
        match arg.as_str() {
            "--mission" => missions.push(rogue_reborn::score::Mission { label: value.split('.').next().unwrap_or(value).to_string(), file: value.into() }),
            "--terrorists" => terrorists = Some(value.parse::<usize>().expect("--terrorists N")),
            "--seconds" => seconds = value.parse().expect("--seconds S"),
            other => panic!("unknown option {other}"),
        }
    }
    for m in &missions {
        match lab::census(m, 1, terrorists, seconds) {
            Ok(rows) => {
                for r in rows {
                    println!("CROSS {} team {} edge {} room {} at {:.0} s centre {:.0} {:.0} {:.0}: {}", m.label, r.team, r.edge, r.room, r.at, r.centre[0], r.centre[1], r.centre[2], r.what);
                }
            }
            Err(e) => eprintln!("rrlab entries: {}: {e}", m.label),
        }
    }
}

fn pairs(args: &[String]) {
    use rogue_reborn::pair_lab as lab;
    let fail = |problem: &str| -> ! {
        eprintln!("rrlab pairs: {problem}");
        eprintln!("usage: rrlab pairs --mission FILE... --arm NAME=OFFLIST... [--seeds N] [--first-seed N] [--seconds S] [--jobs N] [--terrorists N]");
        std::process::exit(2);
    };
    let (mut missions, mut arms, mut seeds, mut first, mut seconds, mut jobs) = (Vec::new(), Vec::new(), 1u64, 1u64, 300.0f32, 1usize);
    let mut terrorists = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let value = it.next().unwrap_or_else(|| fail(&format!("{arg} expects a value")));
        let number = || value.parse::<u64>().ok().filter(|&n| n > 0).unwrap_or_else(|| fail(&format!("{arg} expects a positive integer")));
        match arg.as_str() {
            "--mission" => missions.push(rogue_reborn::score::Mission { label: value.split('.').next().unwrap_or(value).to_string(), file: value.into() }),
            "--arm" => {
                let (name, off) = value.split_once('=').unwrap_or_else(|| fail("--arm is NAME=OFFLIST"));
                rogue_reborn::score::elite_switches(off, false).unwrap_or_else(|e| fail(&e));
                arms.push((name.to_string(), off.to_string()));
            }
            "--seeds" => seeds = number(),
            "--first-seed" => first = number(),
            "--seconds" => seconds = number() as f32,
            "--jobs" => jobs = number() as usize,
            "--terrorists" => terrorists = Some(number() as usize),
            other => fail(&format!("unknown option {other}")),
        }
    }
    if missions.is_empty() || arms.is_empty() {
        fail("--mission and --arm are needed");
    }
    // The arms side by side for each mission and seed, so that the machine's load falls on all alike
    let todo: Vec<(usize, u64, usize)> = (0..missions.len()).flat_map(|m| (first..first + seeds).map(move |s| (m, s))).flat_map(|(m, s)| (0..arms.len()).map(move |a| (m, s, a))).collect();
    let next = std::sync::Mutex::new(todo.into_iter());
    let done = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..jobs {
            scope.spawn(|| loop {
                let Some((m, seed, a)) = next.lock().unwrap().next() else { break };
                match lab::play(&missions[m], seed, &arms[a].1, seconds, terrorists) {
                    Ok(r) => {
                        println!("round {} seed {seed} {}: {} at {:.0} s, lost {}, second {}, failure {}, entries {:?}", missions[m].label, arms[a].0, r.outcome, r.seconds, r.lost, r.second, r.failure.as_deref().unwrap_or("-"), r.through);
                        done.lock().unwrap().push((m, seed, a, r));
                    }
                    Err(e) => fail(&format!("{} seed {seed}: {e}", missions[m].label)),
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|r| (r.0, r.1, r.2));
    let table = |pick: &dyn Fn(usize) -> bool| -> Vec<(String, Vec<lab::Round>)> {
        arms.iter().enumerate().map(|(a, arm)| (arm.0.clone(), done.iter().filter(|r| r.2 == a && pick(r.0)).map(|r| r.3.clone()).collect())).collect()
    };
    for (m, mission) in missions.iter().enumerate() {
        println!("== {}\n{}", mission.label, lab::report(&table(&|x| x == m)));
    }
    if missions.len() > 1 {
        println!("== all\n{}", lab::report(&table(&|_| true)));
    }
}

/// `rrlab campaign`: plays each mission of each campaign in watch mode, the player's man under the
/// AI and every team on its plan, to the mission's end or `--seconds`, and prints a row a mission
/// with why it did not win (see `campaign_run`). `--game-dir` reads an install (its campaigns are
/// every mod with a mission list, or the `--campaign` names), else `./data` is the one campaign.
/// `--check` exits 1 when any mission is not won.
fn campaign(args: &[String]) {
    use rogue_reborn::campaign_run as run;
    let fail = |problem: &str| -> ! {
        eprintln!("rrlab campaign: {problem}");
        eprintln!("usage: rrlab campaign [--game-dir DIR] [--campaign NAME]... [--only MISSION]... [--difficulty easy|medium|hard] [--ai original|elite] [--cheats \"WORDS\"] [--go auto|none] [--no-late-finish] [--orders FILE] [--seconds S] [--seeds N] [--jobs N] [--out FILE.json] [--check]");
        std::process::exit(2);
    };
    let a = run::parse_args(args).unwrap_or_else(|e| fail(&e));
    let cheats = run::cheat_line(&a.cheats).unwrap_or_else(|e| fail(&e));
    let o = run::Options { difficulty: a.difficulty, ai: a.ai, cheats, seconds: a.seconds, go: a.go, late_finish: a.late_finish,
        orders: a.orders.as_ref().map(|f| std::fs::read_to_string(f).unwrap_or_else(|e| fail(&format!("{}: {e}", f.display())))) };
    let root = a.game_dir.as_ref().map(|d| std::path::absolute(d).unwrap_or_else(|_| d.clone()));
    let names: Vec<String> = match &root {
        Some(r) if a.campaigns.is_empty() => rogue_reborn::gamedata::campaign_names(r),
        Some(_) => a.campaigns.clone(),
        None => vec!["data".to_string()],
    };
    let build = option_env!("GIT_HASH").unwrap_or("unknown");
    let mut rows: Vec<run::Row> = Vec::new();
    for name in &names {
        if let Some(r) = &root {
            rogue_reborn::gamedata::set_root(r.clone(), rogue_reborn::gamedata::Play::Campaign(name));
        }
        let list = match run::missions(a.difficulty, &a.only) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("rrlab campaign: {name}: {e}: skipped");
                continue;
            }
        };
        let mut todo: Vec<(usize, u64)> = Vec::new();
        for (k, (mission, found)) in list.iter().enumerate() {
            match found {
                Ok(_) => todo.extend((1..=a.seeds as u64).map(|s| (k, s))),
                Err(e) => {
                    let row = run::Row::failed(name, mission, 1, e.clone());
                    println!("{}", row.line());
                    rows.push(row);
                }
            }
        }
        let next = std::sync::Mutex::new(todo.into_iter());
        let done = std::sync::Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..a.jobs {
                s.spawn(|| loop {
                    let Some((k, seed)) = next.lock().unwrap().next() else { break };
                    let Ok(m) = &list[k].1 else { continue };
                    let row = run::run_mission(name, m, seed, &o);
                    println!("{}", row.line());
                    done.lock().unwrap().push((k, row));
                });
            }
        });
        let mut played = done.into_inner().unwrap();
        played.sort_by_key(|(k, r)| (*k, r.seed));
        rows.extend(played.into_iter().map(|(_, r)| r));
    }
    if rows.is_empty() {
        fail("no missions played");
    }
    println!("{:<14} {:<9} {:>7}  why", "mission", "result", "time");
    for r in &rows {
        println!("{}", r.line());
    }
    println!("{}", run::summary(&rows));
    if let Some(file) = &a.out {
        std::fs::write(file, run::report_json(&rows, &o, &a.cheats, build)).unwrap_or_else(|e| fail(&format!("{file}: {e}")));
        println!("wrote {file}");
    }
    if a.check && rows.iter().any(|r| !r.won()) {
        std::process::exit(1);
    }
}

/// `rrlab testrun-frames`: compares each card's new frame with its reference and writes the frames
/// table, one `list`, `test`, `status`, `share` row a card (see `testrun_frames`)
fn testrun_frames(args: &[String]) {
    let fail = |problem: &str| -> ! {
        eprintln!("rrlab testrun-frames: {problem}");
        eprintln!("usage: rrlab testrun-frames --refs DIR --new DIR [--lists DIR] [--out FILE]");
        std::process::exit(2);
    };
    let (mut refs, mut new, mut lists, mut out) = (None, None, None, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().unwrap_or_else(|| fail(&format!("{arg} expects a value")));
        match arg.as_str() {
            "--refs" => refs = Some(value()),
            "--new" => new = Some(value()),
            "--lists" => lists = Some(value()),
            "--out" => out = Some(value()),
            other => fail(&format!("unknown option {other}")),
        }
    }
    let refs = refs.unwrap_or_else(|| fail("--refs is needed"));
    let new = new.unwrap_or_else(|| fail("--new is needed"));
    // The lists give a card's own tolerance (`frame_tolerance`); a card without one, or with no
    // lists given, has the default. They must load, so a typo in the folder shows.
    let lists = match lists {
        Some(l) => rogue_reborn::testrun::load_lists(Some(&l)).unwrap_or_else(|e| fail(&e)),
        None => Vec::new(),
    };
    let tolerance = |list: &str, test: &str| rogue_reborn::testrun_frames::tolerance_of(&lists, list, test);
    let rows = rogue_reborn::testrun_frames::table(std::path::Path::new(&refs), std::path::Path::new(&new), &tolerance).unwrap_or_else(|e| fail(&e));
    let text: String = rows.iter().map(|r| r.line() + "\n").collect();
    match out {
        Some(f) => std::fs::write(&f, &text).unwrap_or_else(|e| fail(&format!("{f}: {e}"))),
        None => print!("{text}"),
    }
}

/// `rrlab --uniform-shots UNIFORM --out DIR [--game-dir DIR] [--root DIR]... [--stamp S] [--rr PATH]`: the uniform's own
/// model (its place in the uniforms list pairs it with the models list's), drawn by rr eight times round, written
/// `<uniform>_<angle>.png` (512 x 768) into DIR, each in whole (a file written aside, then renamed), then
/// `<uniform>.stamp` holding the model's stamp (S, else the model's own), last. The data folders are `--root`'s when
/// given (GEAR's own view), else the install's. rr runs headless as its `--screenshot` does, each angle stopped after
/// a limit; it is the rr beside rrlab unless `--rr` names one. Exits 1 when a shot is not made.
fn uniform_shots(args: &[String]) {
    use rogue_reborn::launcher::uniform;
    let fail = |problem: &str| -> ! {
        eprintln!("rrlab --uniform-shots: {problem}");
        eprintln!("usage: rrlab --uniform-shots UNIFORM --out DIR [--game-dir DIR] [--rr PATH]");
        std::process::exit(2);
    };
    let mut it = args.iter();
    let name = it.next().cloned().unwrap_or_else(|| fail("no uniform named"));
    let (mut out, mut game_dir, mut rr, mut roots, mut stamp) = (None, None, None, Vec::new(), None);
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().unwrap_or_else(|| fail(&format!("{a} expects a value")));
        match a.as_str() {
            "--out" => out = Some(std::path::PathBuf::from(value())),
            "--game-dir" => game_dir = Some(std::path::PathBuf::from(value())),
            "--rr" => rr = Some(std::path::PathBuf::from(value())),
            "--root" => roots.push(std::path::PathBuf::from(value())),
            "--stamp" => stamp = Some(value()),
            other => fail(&format!("{other} is not an option of --uniform-shots")),
        }
    }
    let out = out.unwrap_or_else(|| fail("--out is needed"));
    let root = game_dir.clone().map_or_else(rogue_reborn::gamedata::root_or_here, |d| std::path::absolute(&d).unwrap_or(d));
    let dp = if roots.is_empty() { rogue_reborn::datapath::DataPath::open(&root) } else { rogue_reborn::datapath::DataPath::from_parts(roots, Vec::new(), root.clone()) };
    let cat = rogue_reborn::shell::kit_page::Catalogue::load(&dp);
    let model = uniform::uniform_model(&cat, &name).unwrap_or_else(|| fail(&format!("{name}: not in these uniforms and models lists, or the lists do not pair place by place")));
    let crp = dp.find(&model).unwrap_or_else(|| fail(&format!("{name}: {model} is not in this install")));
    let stamp = stamp.unwrap_or_else(|| uniform::stamp(&std::fs::read(&crp).unwrap_or_default()));
    let rr = rr.unwrap_or_else(|| std::env::current_exe().map(|e| e.with_file_name(uniform::exe_name("rr"))).unwrap_or_else(|_| uniform::exe_name("rr").into()));
    std::fs::create_dir_all(&out).unwrap_or_else(|e| fail(&format!("{}: {e}", out.display())));
    let stem = uniform::shot_name(&name);
    let mut bad = 0;
    for n in 0..uniform::ANGLES {
        let file = out.join(format!("{stem}_{}.png", uniform::angle_of(n)));
        let drawn = out.join(format!(".{stem}_{}.drawn.png", uniform::angle_of(n)));
        let aside = out.join(format!(".{stem}_{}.png.part", uniform::angle_of(n)));
        let mut cmd = std::process::Command::new(&rr);
        cmd.args(uniform::shot_command(&crp, n, &drawn, Some(&root))).stdout(std::process::Stdio::null());
        let made = uniform::run_bounded(&mut cmd, std::time::Duration::from_secs(ANGLE_SECONDS))
            .and_then(|()| rogue_reborn::testrun_frames::read_png(&drawn))
            .and_then(|img| uniform::shot_from(&img.rgb, img.w, img.h))
            .and_then(|rgb| rogue_reborn::png::write_png(&aside, uniform::SHOT_W, uniform::SHOT_H, &rgb).map_err(|e| e.to_string()))
            .and_then(|()| std::fs::rename(&aside, &file).map_err(|e| e.to_string()));
        let _ = std::fs::remove_file(&aside);
        let _ = std::fs::remove_file(&drawn);
        match made {
            Ok(()) => println!("{}", file.display()),
            Err(e) => {
                eprintln!("rrlab --uniform-shots: {}: {e}", file.display());
                bad += 1;
            }
        }
    }
    if bad > 0 {
        std::process::exit(1);
    }
    // Last: the stamp says the eight are whole and what they were drawn from
    if let Err(e) = std::fs::write(uniform::stamp_path(&out, &stem), &stamp) {
        eprintln!("rrlab --uniform-shots: {stem}.stamp: {e}");
        std::process::exit(1);
    }
}

/// One angle's rr run may take this long, in seconds, before it is stopped (par+: launcher_uniform)
const ANGLE_SECONDS: u64 = 60;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "testrun-frames") {
        testrun_frames(&args[1..]);
        return;
    }
    if args.first().is_some_and(|a| a == "score") {
        score(&args[1..]);
        return;
    }
    if args.first().is_some_and(|a| a == "entries") {
        entries(&args[1..]);
        return;
    }
    if args.first().is_some_and(|a| a == "pairs") {
        pairs(&args[1..]);
        return;
    }
    if args.first().is_some_and(|a| a == "search") {
        search(&args[1..]);
        return;
    }
    if args.first().is_some_and(|a| a == "campaign") {
        campaign(&args[1..]);
        return;
    }
    if args.first().is_some_and(|a| a == "--uniform-shots") {
        uniform_shots(&args[1..]);
        return;
    }
    let mut seconds = 30.0f32;
    let mut navigation = None;
    let mut tactical = None;
    let mut survey = false;
    let mut bake = false;
    let mut audit = false;
    let mut census = false;
    let mut reach = false;
    let mut game_dir: Option<String> = None;
    let mut jobs = 4usize;
    let mut census_maps: Vec<String> = Vec::new();
    let mut out: Option<String> = None;
    let mut detail: Vec<String> = Vec::new();
    let mut focus: Vec<String> = Vec::new();
    let mut only: Vec<String> = Vec::new();
    let mut seed = 42u64;
    let mut tuning = false;
    let mut trace = false;
    let mut perception = false;
    let mut perf = None;
    let mut team = 7usize;
    let mut seconds_given = false;
    let mut load = PerfLoad { asks: 3.0, work: None, rays: None, rooms_first: false };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--tune" => tuning = true,
            "--trace" => trace = true,
            "--perception-check" => perception = true,
            "--navigation" => navigation = Some(it.next().unwrap_or_else(|| usage("--navigation expects a map file"))),
            "--tactical-survey" => survey = true,
            "--tactical-bake" => bake = true,
            "--map-audit" => audit = true,
            "--floor-reach" => reach = true,
            "--game-dir" => game_dir = Some(it.next().unwrap_or_else(|| usage("--game-dir expects a folder"))),
            "--jobs" => jobs = it.next().and_then(|v| v.parse().ok()).filter(|&n| n > 0).unwrap_or_else(|| usage("--jobs expects a positive integer")),
            "--census" => { census = true; audit = true; }
            "--census-map" => {
                census = true;
                audit = true;
                census_maps.push(it.next().unwrap_or_else(|| usage("--census-map expects a level's or mission's name")));
            }
            "--out" => out = Some(it.next().unwrap_or_else(|| usage("--out expects a file"))),
            "--focus" => focus.push(it.next().unwrap_or_else(|| usage("--focus expects a level's name"))),
            "--detail" => detail.push(it.next().unwrap_or_else(|| usage("--detail expects a material name"))),
            "--only" => only.push(it.next().unwrap_or_else(|| usage("--only expects a level's name"))),
            "--tactical-perf" => perf = Some(it.next().unwrap_or_else(|| usage("--tactical-perf expects a map"))),
            "--asks" => load.asks = it.next().and_then(|v| v.parse().ok()).filter(|n: &f32| n.is_finite() && *n >= 0.0).unwrap_or_else(|| usage("--asks expects paths a second")),
            "--work" => load.work = Some(it.next().and_then(|v| {
                let (e, l) = v.split_once(',')?;
                Some(rogue_reborn::sim::tactical::planner::Work { expansions: e.parse().ok()?, body_checks: l.parse().ok()? })
            }).unwrap_or_else(|| usage("--work expects EXPANSIONS,BODY_CHECKS"))),
            "--rays" => load.rays = Some(it.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| usage("--rays expects a count"))),
            "--rooms-first" => load.rooms_first = true,
            "--team" => team = it.next().and_then(|v| v.parse().ok()).filter(|&n| n > 0).unwrap_or_else(|| usage("--team expects a positive integer")),
            "--tactical" => tactical = Some(it.next().unwrap_or_else(|| usage("--tactical expects a map file"))),
            "--bot-seed" => seed = it.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| usage("--bot-seed expects an integer")),
            "--seconds" => {
                seconds = it.next().and_then(|v| v.parse().ok()).unwrap_or_else(|| usage("--seconds expects a number"));
                seconds_given = true;
            }
            "--help" | "-h" => usage(""),
            other => usage(&format!("unknown option {other}")),
        }
    }
    if !seconds.is_finite() || seconds <= 0.0 { usage("--seconds must be positive and finite"); }
    if perception {
        println!("Wi-Fi fairness workload: 4 LAN, 2 Wi-Fi, 40 seconds, identical movement/skills/seeds.");
        println!("perception LAN_shots remote_shots remote_agreement LAN_agreement");
        use rogue_reborn::net::bot::Perception::{Historical, Frame, Sight, Current};
        for perception in [Historical, Frame, Sight, Current] {
            let f = rogue_reborn::net::lab::fight_perception(Tuning::default(), 4, 2, Conditions::wifi(), 40.0, perception);
            println!("{perception:?} {} {} {:.6} {:.6}", f.lan.shots, f.remote.shots, f.remote.agreement(), f.lan.agreement());
            println!("  rejected candidates (LAN, remote): {:?}", f.perception);
        }
        return;
    }
    if let Some(path) = navigation {
        println!("Movement comparison: {path}, {seconds:.0}s, seeds {seed}/{}; two LAN opponents, damage and grenades disabled.", seed.wrapping_add(1));
        println!("Coverage and blocked time are per-player means. Contacts count acquisition starts.");
        println!("policy    patches rooms first_contact contacts blocked_s loop_s moving_window_s search_max_ms wait_s grid_ms nav_MiB search_MiB wall_ms");
        println!("nav_MiB is the bots' grid with its search workspaces; search_MiB is the workspaces alone.");
        for r in rogue_reborn::net::lab::navigation::compare(std::path::Path::new(&path), seconds, seed, trace)
            .unwrap_or_else(|e| usage(&e)) {
            let contact = r.first_contact.map_or("none".to_string(), |s| format!("{s:.2}"));
            println!("{:?} {:.1} {:.1} {contact} {} {:.2} {:.2} {:.2} {:.3} {:.2} {:.1} {:.2} {:.2} {:.0}", r.behavior, r.patches, r.rooms,
                r.contacts, r.blocked, r.circling, r.moving_windows, r.search_ms, r.waiting, r.build_ms, r.bytes as f64 / 1048576.0, r.search_bytes as f64 / 1048576.0, r.elapsed_ms);
        }
        return;
    }
    if let Some(path) = tactical {
        tactical_report(&path);
        return;
    }
    if let Some(name) = perf {
        tactical_perf(&name, team, if seconds_given { seconds } else { 60.0 }, &load);
        return;
    }
    if survey {
        tactical_survey();
        return;
    }
    if bake {
        tactical_bake(&only);
        return;
    }
    if reach {
        floor_reach(game_dir.as_deref(), &only, jobs, out.as_deref());
        return;
    }
    if audit {
        let report = if census { rogue_reborn::mapaudit::run_census(&only, &census_maps).render() } else { rogue_reborn::mapaudit::run(&only, &detail, &focus).render() };
        match out {
            Some(path) => std::fs::write(&path, report).unwrap_or_else(|e| usage(&format!("{path}: {e}"))),
            None => print!("{report}"),
        }
        return;
    }
    if tuning { tune(seconds); return; }

    println!("Fights: bots in the box room, everyone for themselves, {seconds:.0} s each. A ping is a");
    println!("round trip. Wi-Fi is 60 ms with everything lost for a fifth of a second every five");
    println!("seconds or so, and held up for about a third of a second every fifteen.");
    println!();
    println!("A shot agrees when the server and the shooter's screen hit the same player, or both miss.");
    println!("Honored: hits on the shooter's screen the server gave. Unseen: hits the server gave that");
    println!("the shooter's screen showed as misses. Gap: how far the victim, on their own screen, was");
    println!("from where the shot found them (units, about a centimeter; mean and 95th percentile).");
    println!();
    println!("{:<22} {:^39} {:^39}", "", "shooters on the LAN", "shooters over the internet");
    println!("{:<22} {:>6} {:>6} {:>8} {:>7} {:>5} {:>5} {:>6} {:>6} {:>8} {:>7} {:>5} {:>5}",
        "players", "shots", "agree", "honored", "unseen", "gap", "p95", "shots", "agree", "honored", "unseen", "gap", "p95");
    let rows = [
        ("8 LAN", 8, 0, Conditions::lan()),
        ("8 LAN, 2 at 50 ms", 8, 2, internet(0.05)),
        ("8 LAN, 2 at 100 ms", 8, 2, internet(0.10)),
        ("8 LAN, 2 at 150 ms", 8, 2, internet(0.15)),
        ("8 LAN, 2 on Wi-Fi", 8, 2, Conditions::wifi()),
        ("14 LAN, 2 at 100 ms", 14, 2, internet(0.10)),
    ];
    let mut fights = Vec::new();
    for (label, lan, remote, far) in rows {
        let f = fight(lan, remote, far, seconds);
        println!("{label:<22} {} {}", hits(&f.lan), if remote == 0 { String::new() } else { hits(&f.remote) });
        fights.push((label, f));
    }

    println!();
    println!("Delays (ms, mean): from sending the input that fired to being told of the shot, and from");
    println!("dying on the server to being told. Fixes: the server moving a player from where they");
    println!("predicted, a minute, and the worst (units). Bytes: each client's download, and the");
    println!("server's upload to all of them (KB a second).");
    println!();
    println!("{:<22} {:>9} {:>9} {:>9} {:>9} {:>8} {:>8} {:>8} {:>8}",
        "players", "shot LAN", "shot net", "died LAN", "died net", "fixes", "worst", "down KB", "up KB");
    for (label, f) in &fights {
        let fixes = f.lan.fixes + f.remote.fixes;
        let worst = f.lan.worst_fix.max(f.remote.worst_fix);
        let down = mean(&f.meters.iter().map(|(_, m)| m.bytes_in).collect::<Vec<_>>());
        println!("{label:<22} {:>9} {:>9} {:>9} {:>9} {:>8.1} {:>8.0} {:>8.1} {:>8.1}",
            ms(mean(&f.lan.shot_delays)), ms(mean(&f.remote.shot_delays)), ms(mean(&f.lan.death_delays)), ms(mean(&f.remote.death_delays)),
            fixes as f32 * 60.0 / seconds / f.meters.len() as f32, worst, down / 1000.0, f.upload / 1000.0);
    }

    println!();
    println!("Peeking: one player steps out past a corner toward another holding still, again and again.");
    println!("Advantage: how much sooner the one moving sees the other than they are seen (ms). The");
    println!("holder fires whenever their screen shows the peeker. Behind: hits on the peeker while,");
    println!("on their own screen, they were back behind the corner. The last row judges shots where");
    println!("the others are now, not where the shooter saw them, to show what looking back does.");
    println!();
    println!("{:<26} {:>6} {:>10} {:>6} {:>6} {:>8} {:>7} {:>5} {:>5}",
        "holder / peeker", "peeks", "advantage", "shots", "agree", "honored", "behind", "gap", "p95");
    let lan = Conditions::lan();
    let rows = [
        ("LAN / LAN", lan, lan, true),
        ("LAN / 50 ms", lan, internet(0.05), true),
        ("LAN / 100 ms", lan, internet(0.10), true),
        ("LAN / 150 ms", lan, internet(0.15), true),
        ("100 ms / LAN", internet(0.10), lan, true),
        ("100 ms / 100 ms", internet(0.10), internet(0.10), true),
        ("LAN / Wi-Fi", lan, Conditions::wifi(), true),
        ("Wi-Fi / LAN", Conditions::wifi(), lan, true),
        ("100 ms / LAN, judged now", internet(0.10), lan, false),
    ];
    for (label, holder, peeker, looking_back) in rows {
        let p = peek_with(Tuning { lag_compensation: looking_back, ..Tuning::default() }, holder, peeker, seconds);
        let h = &p.holder;
        println!("{label:<26} {:>6} {:>10} {:>6} {:>6} {:>8} {:>7} {:>5} {:>5}",
            p.advantage.len(), ms(mean(&p.advantage)), h.shots, percent(h.agree, h.shots), percent(h.honored, h.seen_hits),
            percent(p.peeker.behind, p.peeker.gaps.len()), units(mean(&p.peeker.gaps)), units(percentile(&p.peeker.gaps, 0.95)));
    }
}
