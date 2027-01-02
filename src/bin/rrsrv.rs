//! The dedicated server: it owns the game and plays it for everyone who connects.
//!
//!   rrsrv --demo                          the built-in box room, with eight characters in it
//!   rrsrv --level rm11 --max-players 4    a level from the game
//!
//! Clients join with `rr --connect HOST:PORT`.
//!
//!   rrsrv --level citystreet_large --teams --rounds
//!                                          Team Survival: one life a round, from the bases
//!   rrsrv --level rm11 --record match.rrs  record the match, to play back later
//!   rrsrv --check match.rrs                play back a match, or a player's recording, and
//!                                          say whether it comes out the same
//!
//! With `RR_HOST_KEY` set to a number, whoever joins with it is the host, who starts each round
//! from the lobby (`rr --host` does this). It is read from the environment so that it never
//! shows in a list of processes.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rogue_reborn::collision::{CollisionWorld, Params};
use rogue_reborn::levels::{BasePair, farthest_base, find_bases, find_level, find_mission_spawns, pick_index};
use rogue_reborn::net::seats::{self, Backup};
use rogue_reborn::net::link::{Conditions, Impaired, UdpLink};
use rogue_reborn::net::proto::{BasePairSetup, NpcSetup, Setup, UNIFORMS};
use rogue_reborn::net::record::{Change, ClientRecording, ServerRecording};
use rogue_reborn::net::server::{ROUND_TIME, Server};
use rogue_reborn::net::lan::Kind;
use rogue_reborn::net::setup::{build_sim, hunt_terrorists, hunt_word, hunt_word_in_teams, portable_path};
use rogue_reborn::mission;
use rogue_reborn::sim::characters::{Characters, place_npcs};
use rogue_reborn::sim::{Event, MAX_PLAYERS};
use rogue_reborn::{actor, demo, map, weapon};

struct Args {
    port: u16,
    demo: bool,
    map: Option<PathBuf>,
    level: Option<String>,
    npcs: usize,
    max_players: usize,
    seed: u64,
    model: PathBuf,
    no_models: bool,
    /// Grenades each player starts with
    grenades: u32,
    /// Stop after this many seconds and say how things stand
    duration: Option<f64>,
    quiet: bool,
    /// Players cannot hurt each other
    no_pvp: bool,
    /// Judge shots against where the others are now, not where the shooter saw them
    no_lag_compensation: bool,
    /// Snapshots sent to each client a second
    snapshot_rate: f32,
    sim_latency: f64,
    sim_jitter: f64,
    sim_loss: f32,
    /// Players are on two sides, starting from a pair of bases: this one of the level's, or one
    /// picked by the seed
    teams: bool,
    base_pair: Option<usize>,
    /// Players cannot hurt their own side
    no_friendly_fire: bool,
    /// Our additions to the original's rules, each off unless asked for: climbing onto a ledge
    /// with the use key, walking while leaning, the smoke grenade's cloud
    climb: bool,
    lean_move: bool,
    fluid_doors: bool,
    smoke_cloud: bool,
    doors_stop_blasts: bool,
    footsteps_heard: bool,
    elite_balance: &'static str,
    leaf_concealment: bool,
    body_clearance: bool,
    hunt_teams: bool,
    cam3p: bool,
    /// How many times as fast as its motion a terrorist's death fall plays, also ours: 1 unless
    /// asked for (one of `DEATH_FALL_SPEEDS`)
    death_fall_speed: f32,
    /// The players' and operatives' guns handle as ours (`Sim::modern_handling`), also ours: off
    /// unless asked for
    modern_handling: bool,
    /// The difficulty the mission's terrorists are placed and hardened at
    difficulty: mission::Difficulty,
    /// Play in rounds with one life each. A round starts when two sides (or players) are there
    /// and all are ready.
    rounds: bool,
    /// A round's length (seconds). Without it rounds have no limit.
    round_time: Option<f32>,
    /// The game is the host's, started for them by `rr --host`: it ends when they leave, or if
    /// they have not come in this long (seconds)
    hosted: bool,
    host_wait: Option<f64>,
    /// Record the match to this file
    record: Option<PathBuf>,
    /// Play back a recording instead of serving
    check: Option<PathBuf>,
    /// The game's install folder, the one with data/ in it
    game_dir: Option<PathBuf>,
    /// A terrorist hunt played together: this many terrorists, on the mission called `mission`
    hunt: Option<usize>,
    mission: Option<String>,
    /// The hunt is played by this plan, and a player for each of these teams of it (by its number) leads it
    plan: Option<PathBuf>,
    seats: Vec<usize>,
    /// The men who come along with them (`seats::Backup`)
    backup: Backup,
    /// Where a split screen's hunt leaves its results, for its starter
    results: Option<PathBuf>,
    /// The commander's settings of his teams, by name
    team: Vec<(String, String)>,
    /// The address listened on
    bind: String,
    /// Where the record of the round goes (`Server::log_to`), none for no record
    events: Option<PathBuf>,
    /// End when the starter's pipe on stdin closes
    watch_parent: bool,
}

fn parse_args() -> Args {
    let mut a = Args {
        port: 27960, demo: false, map: None, level: None, npcs: demo::MAX_NPCS, max_players: 4, seed: 0x5eed,
        model: PathBuf::from("data/character/team_hrt/blue_M_a.CRP"), no_models: false, grenades: 3, duration: None, quiet: false, no_pvp: false, no_lag_compensation: false,
        snapshot_rate: 60.0, sim_latency: 0.0, sim_jitter: 0.0, sim_loss: 0.0, record: None, check: None, game_dir: None, teams: false, base_pair: None, no_friendly_fire: false,
        climb: false, lean_move: false, smoke_cloud: false, doors_stop_blasts: false, footsteps_heard: false, elite_balance: "off", leaf_concealment: false, body_clearance: false, hunt_teams: false, fluid_doors: false, cam3p: false, death_fall_speed: 1.0, modern_handling: false, difficulty: mission::Difficulty::Medium,
        rounds: false, round_time: Some(ROUND_TIME), hosted: false, host_wait: None, hunt: None, mission: None, plan: None, seats: Vec::new(), backup: Backup::None, results: None, team: Vec::new(), bind: "0.0.0.0".to_string(), events: None, watch_parent: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().unwrap_or_else(|| usage(&format!("{name} needs a value")));
        match arg.as_str() {
            "--port" => a.port = value("--port").parse().unwrap_or_else(|_| usage("--port expects a number")),
            "--demo" => a.demo = true,
            "--plan" => a.plan = Some(PathBuf::from(value("--plan"))),
            "--backup" => a.backup = Backup::from_word(&value("--backup")).unwrap_or_else(|| usage("--backup is none, partner or full")),
            "--team-setting" => a.team.push(value("--team-setting").split_once('=').map(|(n, v)| (n.to_string(), v.to_string())).unwrap_or_else(|| usage("--team-setting expects NAME=VALUE"))),
            "--seats" => a.seats = value("--seats").split(',').map(|n| n.trim().parse().unwrap_or_else(|_| usage("--seats expects teams, as in 0,1,3"))).collect(),
            "--bind" => a.bind = value("--bind"),
            "--events" => a.events = Some(PathBuf::from(value("--events"))),
            "--watch-parent" => a.watch_parent = true,
            "--game-dir" => a.game_dir = Some(PathBuf::from(value("--game-dir"))),
            "--map" => a.map = Some(PathBuf::from(value("--map"))),
            "--level" => a.level = Some(value("--level")),
            "--npcs" => a.npcs = value("--npcs").parse().unwrap_or_else(|_| usage("--npcs expects a number")),
            "--max-players" => a.max_players = value("--max-players").parse::<usize>().unwrap_or_else(|_| usage("--max-players expects a number")).clamp(1, MAX_PLAYERS),
            "--seed" => a.seed = value("--seed").parse().unwrap_or_else(|_| usage("--seed expects a number")),
            "--model" => a.model = PathBuf::from(value("--model")),
            "--no-models" => a.no_models = true,
            "--grenades" => a.grenades = value("--grenades").parse().unwrap_or_else(|_| usage("--grenades expects a number")),
            "--duration" => a.duration = Some(value("--duration").parse().unwrap_or_else(|_| usage("--duration expects seconds"))),
            "--quiet" => a.quiet = true,
            "--no-pvp" => a.no_pvp = true,
            "--no-lag-compensation" => a.no_lag_compensation = true,
            "--snapshot-rate" => a.snapshot_rate = value("--snapshot-rate").parse().unwrap_or_else(|_| usage("--snapshot-rate expects snapshots a second")),
            "--sim-latency" => a.sim_latency = value("--sim-latency").parse::<f64>().unwrap_or_else(|_| usage("--sim-latency expects milliseconds")) / 1000.0,
            "--sim-jitter" => a.sim_jitter = value("--sim-jitter").parse::<f64>().unwrap_or_else(|_| usage("--sim-jitter expects milliseconds")) / 1000.0,
            "--sim-loss" => a.sim_loss = value("--sim-loss").parse::<f32>().unwrap_or_else(|_| usage("--sim-loss expects a percentage")) / 100.0,
            "--record" => a.record = Some(PathBuf::from(value("--record"))),
            "--teams" => a.teams = true,
            "--base-pair" => a.base_pair = Some(value("--base-pair").parse().unwrap_or_else(|_| usage("--base-pair expects a number from 1"))),
            "--no-friendly-fire" => a.no_friendly_fire = true,
            "--climb" => a.climb = true,
            "--lean-move" => a.lean_move = true,
            "--fluid-doors" => a.fluid_doors = true,
            "--smoke-cloud" => a.smoke_cloud = true,
            "--doors-stop-blasts" => a.doors_stop_blasts = true,
            "--footsteps-heard" => a.footsteps_heard = true,
            "--leaf-concealment" => a.leaf_concealment = true,
            "--body-clearance" => a.body_clearance = true,
            "--hunt-teams" => a.hunt_teams = true,
            "--elite-balance" => a.elite_balance = "all",
            "--elite-balance-recruit" => a.elite_balance = "recruit",
            "--cam3p" => a.cam3p = true,
            "--modern-handling" => a.modern_handling = true,
            "--death-fall-speed" => {
                let v = value("--death-fall-speed");
                if !rogue_reborn::sim::characters::DEATH_FALL_SPEEDS.contains(&v.as_str()) {
                    usage("--death-fall-speed expects 1, 1.5, 2 or 3");
                }
                a.death_fall_speed = v.parse().unwrap_or(1.0);
            }
            "--difficulty" => a.difficulty = mission::Difficulty::parse(&value("--difficulty")).unwrap_or_else(|| usage("--difficulty expects easy, medium or hard")),
            "--rounds" => a.rounds = true,
            "--round-time" => a.round_time = Some(value("--round-time").parse::<f32>().unwrap_or_else(|_| usage("--round-time expects seconds"))).filter(|&s| s > 0.0),
            "--hosted" => a.hosted = true,
            "--host-wait" => a.host_wait = Some(value("--host-wait").parse().unwrap_or_else(|_| usage("--host-wait expects seconds"))),
            // Played together: no one hurts another player
            "--hunt" => {
                a.hunt = Some(value("--hunt").parse().unwrap_or_else(|_| usage("--hunt expects a number")));
                (a.no_pvp, a.no_friendly_fire) = (true, true);
            }
            "--mission" => a.mission = Some(value("--mission")),
            "--results" => a.results = Some(PathBuf::from(value("--results"))),
            "--check" => a.check = Some(PathBuf::from(value("--check"))),
            "--help" | "-h" => usage(""),
            other => usage(&format!("unknown option {other}")),
        }
    }
    a
}

fn usage(problem: &str) -> ! {
    if !problem.is_empty() {
        eprintln!("rrsrv: {problem}");
    }
    eprintln!("usage: rrsrv [--game-dir DIR] [--demo | --level NAME | --map PATH] [--port N] [--max-players N] [--npcs N] [--seed N]");
    eprintln!("             [--model FILE] [--no-models] [--grenades N] [--duration SECONDS] [--quiet] [--snapshot-rate HZ] [--no-pvp] [--no-lag-compensation]");
    eprintln!("             [--sim-latency MS] [--sim-jitter MS] [--sim-loss PERCENT]   (to make the connection worse)");
    eprintln!("             [--teams [--base-pair N] [--no-friendly-fire]] [--rounds [--round-time SECONDS, 0 for none]] [--record FILE]");
    eprintln!("             [--hosted [--host-wait SECONDS]]   (with RR_HOST_KEY: end the game without the host)");
    eprintln!("             [--difficulty easy|medium|hard] [--climb] [--lean-move] [--fluid-doors] [--smoke-cloud] [--doors-stop-blasts] [--footsteps-heard] [--leaf-concealment] [--hunt-teams] [--cam3p] [--death-fall-speed 1|1.5|2|3] [--modern-handling]   (our additions to the original's rules, off without them)");
    eprintln!("             [--elite-balance | --elite-balance-recruit]   (the terrorists by difficulty, on every difficulty or on Recruit alone; meant for a game under the elite AI; the server does not check it)");
    eprintln!("             [--hunt N --mission NAME]   (a terrorist hunt of N together on that mission; no friendly fire)");
    eprintln!("             [--backup none|partner|full] [--team-setting NAME=VALUE]   (with --seats: the plan's men who come along under the AI, and how they think)");
    eprintln!("             [--plan FILE --seats 0,1,3]   (the hunt's players lead these teams of the plan, with their kit; it starts when all are in and ends when it is won)");
    eprintln!("             [--bind ADDRESS] [--watch-parent]   (end when stdin closes)");
    eprintln!("             [--events FILE]   (keep a record of the round there: every man once a second, shots, orders, noises)");
    eprintln!("       rrsrv --check FILE");
    std::process::exit(if problem.is_empty() { 0 } else { 2 });
}

/// A hunt's players are not to start this close to a terrorist, and the seeds tried for that
const HUNT_CLEAR_METRES: f32 = 20.0;
const HUNT_SEEDS: u64 = 16;


/// How often (seconds) a recording is written out while the match goes on, so that little is
/// lost if the server is stopped
const WRITE_EVERY: f64 = 30.0;

/// Play back a match the server recorded, or what a player recorded, and say whether it comes
/// out as it did
fn check(path: &Path) -> ! {
    let bytes = std::fs::read(path).unwrap_or_else(|e| {
        eprintln!("rrsrv: could not read {}: {e}", path.display());
        std::process::exit(2);
    });
    let result = match ServerRecording::from_bytes(&bytes) {
        Ok(rec) => {
            let joins = rec.ticks.iter().flat_map(|t| &t.changes).filter(|c| matches!(c, Change::Joined { .. })).count();
            println!("a match of {:.1} s on {}, build {}, {joins} joined", rec.seconds(), rec.setup.map, rec.build);
            rec.replay().map(|sim| sim.checksum())
        }
        Err(_) => match ClientRecording::from_bytes(&bytes) {
            Ok(rec) => {
                println!("what a player saw, {:.1} s, build {}", rec.seconds(), rec.build);
                for (tick, now) in &rec.marks {
                    println!("marked at tick {tick}, {:.1} s in", now - rec.steps.first().map_or(0.0, |s| s.now));
                }
                let mut frames = 0;
                rec.replay(|_, _, _, _| frames += 1).map(|sim| {
                    println!("{frames} frames");
                    sim.checksum()
                })
            }
            Err(e) => {
                eprintln!("rrsrv: {} is not a recording of a network game: {e:#}", path.display());
                std::process::exit(2);
            }
        },
    };
    match result {
        Ok(sum) => {
            println!("it plays back the same, ending with checksum {sum:016x}");
            std::process::exit(0);
        }
        Err(e) => {
            println!("{e:#}");
            std::process::exit(1);
        }
    }
}

fn write(rec: Option<ServerRecording>, path: &Path) {
    if let Some(rec) = rec {
        if let Err(e) = rec.write(path) {
            eprintln!("rrsrv: {e:#}");
        }
    }
}

fn main() {
    let mut args = parse_args();
    let starter = args.watch_parent.then(rogue_reborn::net::host::end_with_parent);
    if args.plan.is_some() != !args.seats.is_empty() || args.plan.is_some() && args.hunt.is_none() {
        usage("--plan and --seats go together, with --hunt");
    }
    // Each player leads a team of his own when men come along
    if args.backup != Backup::None && (1..args.seats.len()).any(|i| args.seats[..i].contains(&args.seats[i])) {
        usage("--backup needs a team of its own for each player");
    }
    if args.backup != Backup::None && args.record.is_some() {
        eprintln!("rrsrv: a hunt with the AI's men is not recorded");
        args.record = None;
    }
    let build = option_env!("GIT_HASH").unwrap_or("unknown");
    match rogue_reborn::gamedata::find_install(args.game_dir.as_deref(), None) {
        Ok(Some(dir)) => {
            println!("reading the game from {}", dir.display());
            rogue_reborn::gamedata::set_root(dir, rogue_reborn::gamedata::Play::Menus);
        }
        Ok(None) => {}
        Err(e) => usage(&e),
    }
    if let Some(path) = &args.check {
        check(path);
    }

    // A hunt's mission names its own level
    let hunt_mission = args.hunt.map(|_| {
        let name = args.mission.clone().unwrap_or_else(|| usage("--hunt needs --mission NAME"));
        let found = mission::named(&name, args.difficulty).and_then(|file| Some((mission::map_of(&file)?, file)));
        let (map, file) = found.unwrap_or_else(|| {
            eprintln!("rrsrv: no mission named {name:?} with a level of its own");
            std::process::exit(2);
        });
        // The level by its folder and name, which every machine finds in its own install
        args.level = Some(format!("{}/{}", map.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy(), map.file_stem().unwrap_or_default().to_string_lossy()));
        args.map = None;
        (name, file)
    });

    // The level, and where everyone starts in it
    let (map_name, level_path) = if args.demo || (args.map.is_none() && args.level.is_none()) {
        ("demo".to_string(), None)
    } else {
        let path = match (&args.map, &args.level) {
            (Some(p), _) => p.clone(),
            (None, Some(name)) => find_level(name).unwrap_or_else(|e| {
                eprintln!("rrsrv: {e}");
                std::process::exit(2);
            }),
            (None, None) => unreachable!(),
        };
        (portable_path(&path.display().to_string()), Some(path))
    };
    let level = match &level_path {
        None => demo::map(),
        Some(p) => map::read(p).unwrap_or_else(|e| {
            eprintln!("rrsrv: could not load {}: {e:#}", p.display());
            std::process::exit(2);
        }),
    };
    let world = CollisionWorld::from_map(&level, Params::default());
    let feet = |q: &[f32; 3]| [q[0], world.ground_at(q[0], q[2], q[1] + 100.0).unwrap_or(q[1]), q[2]];
    let (player_spawns, npc_spawns): (Vec<[f32; 3]>, Vec<[f32; 3]>) = match &level_path {
        None => (demo::player_spawns(args.max_players), demo::spawns(args.npcs).into_iter().skip(1).collect()),
        Some(p) => {
            let all = find_mission_spawns(p);
            let (mine, rest) = all.split_at(args.max_players.min(all.len()));
            (mine.iter().map(feet).collect(), rest.to_vec())
        }
    };
    // A hunt's players start together at a base of the level's team game, the one farthest from the terrorists
    let (player_spawns, seed) = match (&hunt_mission, &level_path) {
        (Some((_, file)), Some(path)) if args.plan.is_none() => {
            let (seed, starts) = hunt_starts(&args, file, path, &level, &world);
            (starts.map_or(player_spawns, |s| s.iter().map(feet).collect()), seed)
        }
        _ => (player_spawns, args.seed),
    };
    // The clients place the terrorists from the seed the server tells them
    args.seed = seed;
    // Played by a plan, everyone starts where it puts his team
    let start = args.plan.as_ref().map(|plan| {
        if let Some(size) = args.team.iter().find(|(name, _)| name == "team_size") {
            rogue_reborn::plan::set_team_size(&size.1);
        }
        let mut start = mission::insertion_from(plan, rogue_reborn::plan::StartRule::live(args.seed)).unwrap_or_else(|| {
            eprintln!("rrsrv: the plan {} has nowhere for its teams to start", plan.display());
            std::process::exit(2);
        });
        rogue_reborn::plan::holds::apply(&mut start, plan);
        start
    });
    let seats = start.as_ref().map(|start| {
        // The plan's teams are asked for by their numbers; a team no man is in is not among those that start
        let teams: Vec<usize> = args.seats.iter().filter_map(|&n| start.teams.iter().position(|t| t.number as usize == n)).collect();
        let seats = seats::seat_men(start, &teams, args.backup, |p| rogue_reborn::sim::room_with_floor(&level, &world, p), |at, p| seats::stands_beside(&world, at, p));
        if teams.len() != args.seats.len() || seats.len() < args.seats.len() {
            eprintln!("rrsrv: the plan has no man for each of the teams {:?}", args.seats);
            std::process::exit(2);
        }
        seats
    }).unwrap_or_default();
    let player_spawns = if seats.is_empty() { player_spawns } else { seats[..args.seats.len()].iter().map(|s| s.at).collect() };
    if !seats.is_empty() {
        args.max_players = args.seats.len();
    }
    // In a team game, the pairs of bases the host can choose from, and the one the sides start
    // from
    let (bases, base_pairs) = if !args.teams {
        ([Vec::new(), Vec::new()], Vec::new())
    } else {
        let pairs = match &level_path {
            None => {
                let [blue, gold] = demo::bases();
                vec![BasePair { name: "Box Room".to_string(), blue, gold }]
            }
            Some(p) => find_bases(p),
        };
        if pairs.is_empty() {
            eprintln!("rrsrv: the level has no bases for a team game");
            std::process::exit(2);
        }
        let i = match args.base_pair {
            Some(n) if (1..=pairs.len()).contains(&n) => n - 1,
            Some(n) => usage(&format!("the level has {} pairs of bases, not {n}", pairs.len())),
            None => pick_index(pairs.len(), Some(args.seed)),
        };
        let BasePair { name, blue, gold } = &pairs[i];
        println!("teams start from {name} bases: Blue at {}, Gold at {}", blue.name, gold.name);
        let all: Vec<BasePairSetup> = pairs.iter().map(|p| BasePairSetup { name: p.name.clone(), bases: [&p.blue, &p.gold].map(|b| b.starts().iter().map(feet).collect()) }).collect();
        (all[i].bases.clone(), all)
    };
    if player_spawns.is_empty() {
        eprintln!("rrsrv: the level has nowhere for players to start");
        std::process::exit(2);
    }

    // The characters standing about
    let idle = "up_none_cyc";
    let weapon_def = weapon::read(Path::new("data/kit/pw_mp5k.wpn")).ok();
    let characters = if args.no_models { None } else { Characters::load(&args.model, idle) };
    let actors = actor::read_all(Path::new("data/actor"));
    // The mission's terrorists, which the server and every client place from its file alike.
    // A team game has none.
    let mission_file = level_path.as_deref().and_then(|p| mission::find(p, args.difficulty)).filter(|_| characters.is_some() && !args.teams && args.hunt.is_none());
    let (npcs, faces) = match (&characters, &mission_file) {
        _ if args.teams || args.hunt.is_some() => (Vec::new(), Vec::new()),
        (Some(_), Some(_)) => (Vec::new(), Vec::new()),
        (Some(c), None) => place_npcs(&npc_spawns, &[], usize::MAX, &world, &c.model, &actors, &|_, p| {
            // In the box room they face the players; elsewhere they are dealt a facing
            let first = player_spawns[0];
            if level_path.is_none() { (first[0] - p[0]).atan2(first[2] - p[2]).to_degrees() } else { (p[0] * 7.0 + p[2] * 3.0) % 360.0 }
        }),
        (None, _) => (Vec::new(), Vec::new()),
    };
    let (magazine, reserve) = weapon_def.map_or((30, rogue_reborn::sim::PLAYER_RESERVE), |w| (w.magazine, rogue_reborn::sim::PLAYER_RESERVE));
    let setup = Setup {
        map: map_name.clone(),
        model: args.model.display().to_string(),
        idle: idle.to_string(),
        magazine,
        ammo: magazine,
        reserve,
        grenades: args.grenades,
        speed_scale: 1.0,
        seed: args.seed,
        culling: true,
        pvp: !args.no_pvp,
        friendly_fire: !args.no_friendly_fire,
        respawn: !args.rounds,
        climb: args.climb,
        lean_move: args.lean_move,
        smoke_cloud: args.smoke_cloud,
        doors_stop_blasts: args.doors_stop_blasts,
        footsteps_heard: args.footsteps_heard, leaf_concealment: args.leaf_concealment, body_clearance: args.body_clearance, fluid_doors: args.fluid_doors, elite_balance: rogue_reborn::sim::brain::balance::for_setting(args.elite_balance, args.difficulty),
        cam3p: args.cam3p,
        corpse_settle: false,
        death_fall_speed: args.death_fall_speed,
        modern_handling: args.modern_handling,
        corpse_clear: false,
        difficulty: args.difficulty,
        bases,
        seats,
        uniforms: UNIFORMS.map(String::from),
        base_pairs,
        doors_open: None,
        mission: match (&hunt_mission, args.hunt) {
            (Some((name, _)), Some(count)) => Some(if args.hunt_teams { hunt_word_in_teams(count, name) } else { hunt_word(count, name) }),
            _ => mission_file.map(|m| m.display().to_string()),
        },
        npcs: npcs.iter().zip(&faces).map(|(n, f)| NpcSetup {
            pos: n.pos, floor: n.floor, yaw: n.yaw, scale: n.scale, stagger: n.stagger, actor: f.map(|a| a as u16),
        }).collect(),
    };
    // The server's own copy of the game is built the way every client's is
    drop((characters, world, level));
    let mut sim = build_sim(&setup).unwrap_or_else(|e| {
        eprintln!("rrsrv: {e:#}");
        std::process::exit(2);
    });
    rogue_reborn::net::setup::load_floors(&mut sim, &setup);
    let n_npcs = sim.npcs.len();
    if let Some(m) = &setup.mission {
        eprintln!("rrsrv: {n_npcs} terrorists from {m}");
    }
    // The men who come along, each team under the player who leads it or by its plan
    let squad = start.filter(|_| args.backup != Backup::None).map(|start| {
        let feet = setup.seats[0].at;
        let nav = rogue_reborn::net::tactics::Navigation::for_squad_alone(&sim, &setup.map, feet, Some(&start));
        let orders: Vec<_> = start.teams.iter().map(|t| (t.number, t.orders.clone())).collect();
        let mut squad = seats::raise(&mut sim, Some(nav), &setup.seats, args.seats.len(), &orders);
        let saved = |name: &str| args.team.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
        squad.take_settings(&rogue_reborn::sim::squad::TeamSettings::from_saved(saved), args.seed);
        // The men behind each player stay with him, and the other teams where they are, until a player orders a search
        squad.set_search_on_order(true);
        println!("{} men come along", setup.seats.len() - args.seats.len());
        squad
    });
    let mut server = Server::new(sim, setup, build, player_spawns);
    if let Some(squad) = squad {
        server.set_squad(squad, args.seats.len());
    }
    server.set_snapshot_rate(args.snapshot_rate);
    // No one is shot while the others still load
    if args.plan.is_some() {
        server.wait_for(args.max_players);
        server.set_couch();
    }
    server.set_lag_compensation(!args.no_lag_compensation);
    // The host's key, which only a number other than 0 is
    let key = std::env::var("RR_HOST_KEY").ok().map(|k| k.trim().parse::<u64>().unwrap_or_else(|_| usage("RR_HOST_KEY must be a number")));
    let key = key.filter(|&k| k != 0);
    if args.hosted && key.is_none() {
        usage("--hosted needs RR_HOST_KEY, the host's key");
    }
    if let Some(key) = key {
        server.set_host_key(key, args.hosted);
        if let Some(wait) = args.host_wait {
            server.set_host_wait(wait);
        }
        println!("waiting for the host{}", if args.hosted { ", without whom the game ends" } else { "" });
    }
    if args.rounds {
        server.play_rounds();
        server.set_time_limit(args.round_time);
    }
    server.set_mods(rogue_reborn::gamedata::network_mods());
    // A hosted game answers searches of the local network
    if args.hosted {
        match (&hunt_mission, &args.level) {
            (Some((name, _)), _) => server.set_listing(Kind::Hunt, name, args.max_players),
            (None, Some(level)) if args.teams => server.set_listing(Kind::Team, level, args.max_players),
            _ => {}
        }
    }
    if args.record.is_some() {
        server.record();
    }
    // A record that cannot be written is no reason not to play
    if let Some(Err(e)) = args.events.as_ref().map(|path| server.log_to(path)) {
        eprintln!("rrsrv: no record of the round: {e}");
    }

    server.make_ready();

    let mut link = Impaired::new(
        UdpLink::bind(&format!("{}:{}", args.bind, args.port)).unwrap_or_else(|e| {
            eprintln!("rrsrv: cannot listen on port {}: {e}", args.port);
            std::process::exit(1);
        }),
        Conditions { latency: args.sim_latency, jitter: args.sim_jitter, loss: args.sim_loss, duplicate: 0.0, ..Conditions::NONE },
        args.seed,
    );
    println!("rrsrv build {build} listening on port {} for up to {} players: {map_name}, {n_npcs} characters", args.port, args.max_players);
    if args.sim_latency > 0.0 || args.sim_loss > 0.0 {
        println!("pretending to be a bad connection: {:.0} ms each way, {:.0} ms jitter, {:.0}% loss", args.sim_latency * 1000.0, args.sim_jitter * 1000.0, args.sim_loss * 100.0);
    }

    let start = Instant::now();
    let mut players = 0;
    let mut written = 0.0;
    let mut load = rogue_reborn::net::host::Load::default();
    loop {
        let now = start.elapsed().as_secs_f64();
        link.set_time(now);
        for line in starter.iter().flat_map(|s| s.try_iter()) {
            if let Some(place) = rogue_reborn::net::host::gone_of(&line) {
                println!("t={now:.2} the window of place {place} is gone");
                server.gone(place);
            }
        }
        let (tick, began) = (server.tick, Instant::now());
        let events = server.update(now, &mut link);
        if server.tick != tick {
            load.took(began.elapsed().as_secs_f32() * 1000.0);
        }
        if let Some(line) = load.minute(now).filter(|_| !args.quiet) {
            println!("t={now:.2} {line}");
        }
        for event in events {
            match &event {
                _ if args.quiet => {}
                Event::Log(line) => println!("{line}"),
                Event::Kill { killer_name, victim_name, cause, .. } => println!("t={now:.2} {victim_name} is down: {}{killer_name}", if killer_name.is_empty() { cause.name().to_string() } else { format!("{} by ", cause.name()) }),
                _ => {}
            }
        }
        if server.players() != players {
            players = server.players();
            println!("t={now:.2} {players} player{} connected", if players == 1 { "" } else { "s" });
        }
        if args.duration.is_some_and(|d| now >= d) {
            break;
        }
        if let Some(why) = server.ended() {
            println!("t={now:.2} the game is over: {why}");
            break;
        }
        if let Some(path) = args.record.as_ref().filter(|_| now - written >= WRITE_EVERY) {
            write(server.recording(), path);
            written = now;
        }
        std::thread::sleep(Duration::from_millis(1));
    }

    // How things stand, for whoever wants to check
    println!("server stopped at tick {}, checksum {:016x}", server.tick, server.sim.checksum());
    server.flush_log();
    if let Some(path) = &args.record {
        write(server.recording(), path);
        println!("recorded the match to {}", path.display());
    }
    if server.snapshots_sent > 0 {
        println!("sent {} snapshots, {} bytes each on average", server.snapshots_sent, server.snapshot_bytes / server.snapshots_sent);
    }
    for (i, p) in server.sim.players.iter().enumerate().filter(|(_, p)| p.active) {
        println!("player {i} pos=({:.1}, {:.1}, {:.1}) ammo={} grenades={} kills={} deaths={} hp={:.0}", p.player.pos[0], p.player.pos[1], p.player.pos[2], p.ammo, p.grenades_left, p.kills, p.deaths, p.hp);
    }
    // A hunt to be played again leaves none: the next one's are the ones to show
    if let Some((path, r)) = args.results.as_ref().filter(|_| !server.again()).zip(server.hunt_record())
        && let Err(e) = std::fs::write(path, r.to_json())
    {
        eprintln!("rrsrv: could not write the results: {e}");
    }
    if server.again() {
        std::process::exit(rogue_reborn::net::host::AGAIN);
    }
}

/// The seed of a hunt and where its players start: the places of one side of a team game on this level, of the
/// side farthest from the hunt's terrorists. A seed that leaves no side clear of them gives way to the next, the
/// clearest of those tried winning. No places on a level without bases, where the players start as in any game
fn hunt_starts(args: &Args, mission_file: &Path, level_path: &Path, level: &dyn rogue_reborn::level::Level, world: &CollisionWorld) -> (u64, Option<Vec<[f32; 3]>>) {
    let pairs = find_bases(level_path);
    // The terrorists as they will be placed, dressed from characters of their own so the game's stay as they are
    let mut probe = Characters::load(&args.model, "up_none_cyc");
    let mut best: Option<(u64, Vec<[f32; 3]>, f32)> = None;
    for seed in (0..HUNT_SEEDS).map(|i| args.seed.wrapping_add(i)) {
        let placed = probe.as_mut().zip(args.hunt).and_then(|(c, count)| hunt_terrorists(mission_file, level, world, c, seed, args.difficulty, count, args.hunt_teams, args.hunt_teams).ok());
        let at: Vec<[f32; 3]> = placed.unwrap_or_default().iter().map(|n| n.pos).collect();
        let Some((base, near)) = farthest_base(&pairs, args.max_players, &at) else { break };
        if best.as_ref().is_none_or(|b| near > b.2) {
            best = Some((seed, base.starts().into_iter().take(args.max_players).collect(), near));
        }
        if near >= HUNT_CLEAR_METRES * mission::UNITS_PER_METRE {
            break;
        }
    }
    match best {
        Some((seed, starts, near)) => {
            println!("players start at a base, {:.0} m from the nearest terrorist", near / mission::UNITS_PER_METRE);
            (seed, Some(starts))
        }
        None => (args.seed, None),
    }
}
